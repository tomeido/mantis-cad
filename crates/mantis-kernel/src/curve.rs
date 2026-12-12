//! Curve types. All parametrized over normalized t in [0,1].
//!
//! Parametrization notes:
//! * `Line`: linear in t.
//! * `Polyline`: chord-length parametrized (t proportional to distance along
//!   the polyline), so `divide` yields evenly spaced points.
//! * `Circle`/`Arc`: angular (t linear in angle) — evaluation is exact.
//! * `Nurbs`: t mapped linearly onto the active knot domain
//!   `[knots[degree], knots[n]]`, evaluated with rational de Boor.
//! * `PolyCurve`: equal parameter intervals for each exact constituent curve.

use crate::math::{BBox, Mat4, Plane, Vec3, EPS};
use crate::polycurve::PolyCurve;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
#[path = "curve_array.rs"]
mod array;
pub(crate) use array::ArcLengthMap;
pub use array::{ArrayCurveOrientation, ArrayCurveSpacing, MAX_CURVE_ARRAY_COUNT};
#[path = "curve_cutter.rs"]
mod cutter;
#[path = "curve_intersection.rs"]
mod intersection;
pub use cutter::cut_curve;
#[path = "curve_interpolation.rs"]
mod interpolation;
pub use interpolation::KnotSpacing;
pub(crate) use interpolation::UniformSplineFit;
#[path = "curve_insert_knot.rs"]
mod insert_knot;
#[path = "curve_rebuild.rs"]
mod rebuild;
#[path = "curve_reduce_polyline.rs"]
mod reduce_polyline;
#[path = "curve_remove_knot.rs"]
mod remove_knot;
#[path = "curve_trim.rs"]
mod trim;
pub use intersection::{curve_intersections, CurveIntersection, IntersectingLines};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Curve {
    Line {
        a: Vec3,
        b: Vec3,
    },
    /// `closed` implies an implicit segment from last back to first point.
    Polyline {
        points: Vec<Vec3>,
        closed: bool,
    },
    Circle {
        plane: Plane,
        radius: f64,
    },
    /// Angles in radians measured in the plane from x_axis toward y_axis.
    Arc {
        plane: Plane,
        radius: f64,
        start_angle: f64,
        end_angle: f64,
    },
    Nurbs(NurbsCurve),
    PolyCurve(PolyCurve),
}

/// Non-rational-capable NURBS curve (weights supported).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NurbsCurve {
    pub degree: usize,
    pub control_points: Vec<Vec3>,
    pub weights: Vec<f64>,
    /// Knot vector, length = control_points.len() + degree + 1.
    /// Open splines generally use clamped knots. Periodic splines use
    /// unclamped knots and repeat the leading control points at the end.
    pub knots: Vec<f64>,
}

pub(crate) const MAX_DEGREE: usize = 11;
const MAX_POINTS: usize = 100;

/// Evaluate the local nonzero B-spline basis over the normalized domain.
fn spline_basis(curve: &NurbsCurve, t: f64) -> (usize, [f64; MAX_DEGREE + 1]) {
    let degree = curve.degree;
    let count = curve.control_points.len();
    let knots = &curve.knots;
    let parameter = knots[degree] + t * (knots[count] - knots[degree]);
    let span = degree + knots[degree + 1..count].partition_point(|&knot| knot <= parameter);
    let mut values = [0.0; MAX_DEGREE + 1];
    values[0] = 1.0;
    for level in 1..=degree {
        let mut previous = 0.0;
        for (index, weight) in values[..level].iter_mut().enumerate() {
            let left = parameter - knots[span + 1 + index - level];
            let right = knots[span + index + 1] - parameter;
            let fraction = *weight / (left + right);
            *weight = previous + right * fraction;
            previous = left * fraction;
        }
        values[level] = previous;
    }
    (span - degree, values)
}

/// Clamped uniform knot vector for `n` control points of `degree`:
/// `degree+1` zeros, uniformly increasing interior knots, `degree+1` ones.
fn clamped_uniform_knots(n: usize, degree: usize) -> Vec<f64> {
    let mut knots = Vec::with_capacity(n + degree + 1);
    let interior = n - degree; // number of spans; n > degree assumed
    knots.resize(degree + 1, 0.0);
    for i in 1..interior {
        knots.push(i as f64 / interior as f64);
    }
    knots.resize(knots.len() + degree + 1, 1.0);
    knots
}

impl NurbsCurve {
    pub(crate) fn has_valid_data(&self) -> bool {
        let count = self.control_points.len();
        self.degree > 0
            && self.degree < count
            && self.knots.len() == count + self.degree + 1
            && self.weights.len() == count
            && self.control_points.iter().all(|point| point.is_finite())
            && self
                .weights
                .iter()
                .all(|weight| weight.is_finite() && *weight > 0.0)
            && self.knots.iter().all(|knot| knot.is_finite())
            && self.knots.windows(2).all(|pair| pair[0] <= pair[1])
    }

    fn repeated_control_vertices(&self) -> Result<usize, String> {
        if !self.has_valid_data() {
            return Err("The NURBS control points, knots or weights are invalid.".into());
        }
        let total = self.control_points.len();
        let degree = self.degree;
        let clamped_start = self.knots[0] == self.knots[degree];
        let clamped_end = self.knots[total] == self.knots[total + degree];
        let periodic = !clamped_start
            && !clamped_end
            && total > 2 * degree
            && self.control_points[..degree] == self.control_points[total - degree..]
            && self.weights[..degree] == self.weights[total - degree..]
            && self.point_at(0.0).distance(self.point_at(1.0))
                < 1e-9 * BBox::from_points(&self.control_points).diagonal().max(1.0);
        let seam = clamped_start && clamped_end && coincident_curve_endpoints(&self.control_points);
        Ok(if periodic { degree } else { usize::from(seam) })
    }

    fn set_control_vertex(&mut self, index: usize, point: Vec3) -> Result<(), String> {
        let repeated = self.repeated_control_vertices()?;
        let count = self.control_points.len() - repeated;
        if index >= count {
            return Err(control_vertex_range(count));
        }
        self.control_points[index] = point;
        if index < repeated {
            self.control_points[count + index] = point;
        }
        Ok(())
    }

    /// Build a spline using `points` as its control points. Use
    /// [`Curve::interpolate`] to specify points along the spline itself.
    /// Degree is clamped to points.len()-1. Panics never; returns None if
    /// points.len() < 2.
    ///
    /// `closed == true` builds a *periodic* curve: the first `degree` control
    /// points are appended again at the end (`n + degree` control points
    /// total) and the knot vector is uniform and unclamped
    /// (`0, 1, 2, …, n + 2*degree`), giving an exactly closed curve with
    /// C^(degree-1) continuity across the seam.
    pub fn from_points(points: &[Vec3], degree: usize, closed: bool) -> Option<NurbsCurve> {
        if points.len() < 2 {
            return None;
        }
        let n = points.len();
        let degree = degree.clamp(1, n - 1);
        if closed {
            let mut cps = points.to_vec();
            cps.extend_from_slice(&points[..degree]);
            let m = cps.len(); // n + degree
            let knots = (0..m + degree + 1).map(|i| i as f64).collect();
            Some(NurbsCurve {
                degree,
                control_points: cps,
                weights: vec![1.0; m],
                knots,
            })
        } else {
            Some(NurbsCurve {
                degree,
                control_points: points.to_vec(),
                weights: vec![1.0; n],
                knots: clamped_uniform_knots(n, degree),
            })
        }
    }

    /// De Boor evaluation at normalized t in [0,1].
    ///
    /// Robust against malformed data: a wrong-length knot vector is replaced
    /// (locally, without mutating self) by a clamped uniform one; missing
    /// weights default to 1; non-positive weights are clamped to a tiny
    /// positive value. Never panics.
    pub fn point_at(&self, t: f64) -> Vec3 {
        let n = self.control_points.len();
        if n == 0 {
            return Vec3::ZERO;
        }
        if n == 1 {
            return self.control_points[0];
        }
        let p = self.degree.min(n - 1);
        // Validate/repair the knot vector.
        let repaired;
        let knots: &[f64] = if self.knots.len() == n + p + 1
            && self.knots.windows(2).all(|w| w[0] <= w[1])
            && self.knots.iter().all(|k| k.is_finite())
        {
            &self.knots
        } else {
            repaired = clamped_uniform_knots(n, p.max(1));
            if repaired.len() != n + p + 1 {
                // p == 0 fallback: piecewise-constant; just return nearest cp.
                let i = ((t.clamp(0.0, 1.0) * (n - 1) as f64).round() as usize).min(n - 1);
                return self.control_points[i];
            }
            &repaired
        };
        self.point_at_knots(t, knots, p)
    }

    /// Evaluate a previously validated knot vector. Adaptive division reuses
    /// its validation instead of rescanning all knots for every sample.
    fn point_at_knots(&self, t: f64, knots: &[f64], p: usize) -> Vec3 {
        let n = self.control_points.len();
        let w = |i: usize| self.weights.get(i).copied().unwrap_or(1.0).max(1e-12);

        let lo = knots[p];
        let hi = knots[n];
        if !(hi - lo).is_finite() || hi - lo < 1e-12 {
            return self.control_points[0];
        }
        let u = lo + (hi - lo) * t.clamp(0.0, 1.0);
        // Knot span k in [p, n-1] with knots[k] <= u (< knots[k+1] except at end).
        let k = (p + knots[p..n].partition_point(|&knot| knot <= u))
            .saturating_sub(1)
            .clamp(p, n - 1);
        // Rational de Boor in homogeneous coordinates.
        let mut dx: Vec<Vec3> = (0..=p)
            .map(|j| self.control_points[j + k - p] * w(j + k - p))
            .collect();
        let mut dw: Vec<f64> = (0..=p).map(|j| w(j + k - p)).collect();
        for r in 1..=p {
            for j in (r..=p).rev() {
                let i = j + k - p;
                let den = knots[i + p - r + 1] - knots[i];
                let a = if den.abs() < 1e-12 {
                    0.0
                } else {
                    (u - knots[i]) / den
                };
                dx[j] = dx[j - 1] * (1.0 - a) + dx[j] * a;
                dw[j] = dw[j - 1] * (1.0 - a) + dw[j] * a;
            }
        }
        if dw[p].abs() < 1e-12 {
            dx[p]
        } else {
            dx[p] / dw[p]
        }
    }

    /// (normalized parameter, point, cumulative chord length), ordered by t.
    fn arc_length_table(&self, max_samples: usize) -> Vec<(f64, Vec3, f64)> {
        use std::collections::VecDeque;
        let max_seeds = 4097.min(max_samples);
        let n = self.control_points.len();
        let p = self.degree.min(n.saturating_sub(1));
        let valid_knots = n >= 2
            && self.knots.len() == n + p + 1
            && self.knots.iter().all(|k| k.is_finite())
            && self.knots.windows(2).all(|k| k[0] <= k[1]);
        let point = |t| {
            if valid_knots {
                self.point_at_knots(t, &self.knots, p)
            } else {
                self.point_at(t)
            }
        };
        // Uniform seeds expose inflections within a single polynomial span;
        // knot seeds retain short/nonuniform spans and degree-one corners.
        let mut seeds: Vec<f64> = (0..=32).map(|i| i as f64 / 32.0).collect();
        if valid_knots {
            let lo = self.knots[p];
            let extent = self.knots[n] - lo;
            if extent.is_finite() && extent >= 1e-12 {
                for knot in self.knots[p + 1..n].iter().copied() {
                    if knot > lo && knot < self.knots[n] {
                        seeds.push((knot - lo) / extent);
                        if seeds.len() > max_seeds {
                            // Keep the allocation and subdivision work bounded
                            // even for externally supplied, extremely dense knots.
                            seeds = (0..max_seeds)
                                .map(|i| i as f64 / (max_seeds - 1) as f64)
                                .collect();
                            break;
                        }
                    }
                }
            }
        }
        seeds.sort_by(f64::total_cmp);
        seeds.dedup();
        let mut samples: Vec<_> = seeds.iter().map(|&t| (t, point(t), 0.0)).collect();
        let mut pending: VecDeque<_> = samples
            .windows(2)
            .map(|s| (s[0].0, s[0].1, s[1].0, s[1].1, 0u8))
            .collect();
        let tolerance = (BBox::from_points(&self.control_points).diagonal() * 1e-7).max(1e-10);
        while samples.len() < max_samples {
            let Some((t0, a, t1, b, depth)) = pending.pop_front() else {
                break;
            };
            let tm = t0 + (t1 - t0) * 0.5;
            if tm <= t0 || tm >= t1 {
                continue;
            }
            let middle = point(tm);
            samples.push((tm, middle, 0.0));
            // Also detect nonlinear speed on a geometrically straight rational
            // span: curvature/chord-length excess alone would miss that case.
            let deviation = middle.distance(a * 0.5 + b * 0.5);
            if depth < 24 && (depth < 2 || deviation > tolerance) {
                pending.push_back((t0, a, tm, middle, depth + 1));
                pending.push_back((tm, middle, t1, b, depth + 1));
            }
        }
        samples.sort_by(|a, b| a.0.total_cmp(&b.0));
        for i in 1..samples.len() {
            samples[i].2 = samples[i - 1].2 + samples[i - 1].1.distance(samples[i].1);
        }
        samples
    }
}

fn coincident_curve_endpoints(points: &[Vec3]) -> bool {
    points.len() > 2
        && points[0].distance(points[points.len() - 1])
            < 1e-9 * BBox::from_points(points).diagonal().max(1.0)
}

fn control_vertex_range(count: usize) -> String {
    format!("The control point index must be between 1 and {count}.")
}

/// Effective vertex list of a polyline for evaluation: if `closed` and the
/// endpoints do not already coincide, the first point is appended.
fn polyline_effective(points: &[Vec3], closed: bool) -> Vec<Vec3> {
    let mut pts = points.to_vec();
    if closed {
        if let (Some(first), Some(last)) = (points.first(), points.last()) {
            if first.distance(*last) > EPS {
                pts.push(*first);
            }
        }
    }
    pts
}

/// Cumulative chord lengths (len = pts.len()); returns (cumulative, total).
fn cumulative_lengths(pts: &[Vec3]) -> (Vec<f64>, f64) {
    let mut cum = Vec::with_capacity(pts.len());
    let mut acc = 0.0;
    cum.push(0.0);
    for i in 1..pts.len() {
        acc += pts[i - 1].distance(pts[i]);
        cum.push(acc);
    }
    (cum, acc)
}

/// Point on a chord-length parametrized polyline at t in [0,1].
fn polyline_point(pts: &[Vec3], t: f64) -> Vec3 {
    match pts.len() {
        0 => Vec3::ZERO,
        1 => pts[0],
        _ => {
            let (cum, total) = cumulative_lengths(pts);
            if total < EPS {
                return pts[0];
            }
            let target = total * t.clamp(0.0, 1.0);
            // Find segment containing target.
            let mut i = 0;
            while i + 2 < pts.len() && cum[i + 1] < target {
                i += 1;
            }
            let seg = cum[i + 1] - cum[i];
            let local = if seg < EPS {
                0.0
            } else {
                (target - cum[i]) / seg
            };
            pts[i].lerp(pts[i + 1], local)
        }
    }
}

/// Unit direction of the polyline segment containing t (chord-length param).
fn polyline_tangent(pts: &[Vec3], t: f64) -> Vec3 {
    if pts.len() < 2 {
        return Vec3::ZERO;
    }
    let (cum, total) = cumulative_lengths(pts);
    if total < EPS {
        return Vec3::ZERO;
    }
    let target = total * t.clamp(0.0, 1.0);
    let mut i = 0;
    while i + 2 < pts.len() && cum[i + 1] <= target {
        i += 1;
    }
    // Skip zero-length segments deterministically (prefer forward).
    let mut j = i;
    while j + 1 < pts.len() && pts[j].distance(pts[j + 1]) < EPS {
        j += 1;
    }
    if j + 1 < pts.len() {
        (pts[j + 1] - pts[j]).normalized()
    } else {
        (pts[i + 1] - pts[i]).normalized()
    }
}

/// Exact rational-quadratic NURBS representation of a circular arc from
/// `a0` to `a1` (radians, in-plane). Splits the sweep into <= 90° pieces;
/// weights are cos(dθ/2) at the tangent-intersection control points.
/// Affine transforms of its control points reproduce the transformed conic
/// exactly, which is how ellipses (non-uniformly scaled circles) are handled.
fn arc_to_nurbs(plane: &Plane, radius: f64, a0: f64, a1: f64) -> NurbsCurve {
    let sweep = a1 - a0;
    let on = |ang: f64, r: f64| plane.point_at(r * ang.cos(), r * ang.sin());
    if sweep.abs() < EPS || radius.abs() < EPS {
        // Degenerate: a two-point "curve" at the same location.
        let p = on(a0, radius);
        return NurbsCurve {
            degree: 1,
            control_points: vec![p, p],
            weights: vec![1.0, 1.0],
            knots: vec![0.0, 0.0, 1.0, 1.0],
        };
    }
    let narcs = ((sweep.abs() / std::f64::consts::FRAC_PI_2).ceil() as usize).max(1);
    let dth = sweep / narcs as f64;
    let w1 = (dth / 2.0).cos();
    let mut cps = Vec::with_capacity(2 * narcs + 1);
    let mut wts = Vec::with_capacity(2 * narcs + 1);
    cps.push(on(a0, radius));
    wts.push(1.0);
    for i in 1..=narcs {
        let ta = a0 + dth * (i - 1) as f64;
        let tb = a0 + dth * i as f64;
        let mid = 0.5 * (ta + tb);
        let rr = radius / w1; // tangent-line intersection radius
        cps.push(plane.point_at(rr * mid.cos(), rr * mid.sin()));
        wts.push(w1);
        cps.push(on(tb, radius));
        wts.push(1.0);
    }
    let mut knots = vec![0.0, 0.0, 0.0];
    for i in 1..narcs {
        let v = i as f64 / narcs as f64;
        knots.push(v);
        knots.push(v);
    }
    knots.extend_from_slice(&[1.0, 1.0, 1.0]);
    NurbsCurve {
        degree: 2,
        control_points: cps,
        weights: wts,
        knots,
    }
}

fn three_point_circle(points: [Vec3; 3]) -> Result<(Plane, f64), String> {
    let [a, b, c] = points;
    let u = b - a;
    let v = c - a;
    let scale = [u.x, u.y, u.z, v.x, v.y, v.z]
        .into_iter()
        .map(f64::abs)
        .fold(0.0, f64::max);
    if !u.is_finite() || !v.is_finite() || !scale.is_finite() || scale == 0.0 {
        return Err("Provide three different finite circle points.".into());
    }
    let u = u / scale;
    let v = v / scale;
    let cross = u.cross(v);
    let area = cross.length();
    if area <= 1e-12 * u.length() * v.length() {
        return Err("The three circle points must not be collinear.".into());
    }
    let normal = cross / area;
    let offset = (v.cross(normal) * u.length_sq() + normal.cross(u) * v.length_sq()) / (2.0 * area);
    let normalized_radius = offset.length();
    let radius = normalized_radius * scale;
    let center = a + offset * scale;
    if !center.is_finite() || !radius.is_finite() || radius <= 0.0 {
        return Err("The circle exceeds the supported model range.".into());
    }
    let x_axis = -offset / normalized_radius;
    let y_axis = normal.cross(x_axis);
    Ok((
        Plane {
            origin: center,
            x_axis,
            y_axis,
        },
        radius,
    ))
}

/// True if a linear map is conformal on the given plane (its x/y axes stay
/// orthogonal and equally scaled), returning the mapped orthonormal axes and
/// scale factor.
fn conformal_in_plane(m: &Mat4, plane: &Plane) -> Option<(Vec3, Vec3, f64)> {
    let u = m.transform_vector(plane.x_axis);
    let v = m.transform_vector(plane.y_axis);
    let (lu, lv) = (u.length(), v.length());
    if lu < EPS || lv < EPS {
        return None;
    }
    let scale_tol = 1e-9 * lu.max(lv);
    if (lu - lv).abs() > scale_tol || u.dot(v).abs() > 1e-9 * lu * lv {
        return None;
    }
    Some((u / lu, v / lv, 0.5 * (lu + lv)))
}

impl Curve {
    /// Reverse the parameter direction exactly, retaining the closed-curve seam.
    pub fn reversed(&self) -> Result<Curve, String> {
        Ok(match self {
            Curve::Line { a, b } => Curve::Line { a: *b, b: *a },
            Curve::Polyline { points, closed } => {
                let mut points = points.clone();
                // With an implicit closing segment, keep the first point as the
                // seam. Explicitly duplicated endpoints already reverse exactly.
                if *closed && points.len() > 1 && points[0].distance(points[points.len() - 1]) > EPS
                {
                    points[1..].reverse();
                } else {
                    points.reverse();
                }
                Curve::Polyline {
                    points,
                    closed: *closed,
                }
            }
            Curve::Circle { plane, radius } => {
                let mut plane = *plane;
                plane.y_axis = -plane.y_axis;
                Curve::Circle {
                    plane,
                    radius: *radius,
                }
            }
            Curve::Arc {
                plane,
                radius,
                start_angle,
                end_angle,
            } => Curve::Arc {
                plane: *plane,
                radius: *radius,
                start_angle: *end_angle,
                end_angle: *start_angle,
            },
            Curve::Nurbs(nurbs) => {
                let mut n = nurbs.clone();
                let count = n.control_points.len();
                if count < 2
                    || n.degree == 0
                    || n.degree >= count
                    || n.knots.len() != count + n.degree + 1
                    || n.weights.len() != count
                    || !n.knots.windows(2).all(|w| w[0] <= w[1])
                    || n.knots[count] <= n.knots[n.degree]
                    || n.weights.iter().any(|w| *w <= 0.0)
                {
                    return Err(
                        "reverse_curve: malformed NURBS control points, weights or knots".into(),
                    );
                }
                let first = n.knots[0];
                let last = n.knots[n.knots.len() - 1];
                n.control_points.reverse();
                n.weights.reverse();
                n.knots = n.knots.iter().rev().map(|k| first + (last - k)).collect();
                Curve::Nurbs(n)
            }
            Curve::PolyCurve(poly) => Curve::PolyCurve(PolyCurve::new(
                poly.segments()
                    .iter()
                    .rev()
                    .map(Curve::reversed)
                    .collect::<Result<_, _>>()?,
                poly.is_closed(),
            )?),
        })
    }

    /// Return each independently editable part, preserving traversal order.
    /// A closed polyline contributes its closing edge.
    pub fn exploded(&self) -> Vec<Curve> {
        match self {
            Curve::PolyCurve(poly) => poly.segments().to_vec(),
            Curve::Polyline { points, closed } => {
                let mut points = polyline_effective(points, *closed);
                points.dedup();
                let segments: Vec<_> = points
                    .windows(2)
                    .map(|p| Curve::Line { a: p[0], b: p[1] })
                    .collect();
                if segments.is_empty() {
                    vec![self.clone()]
                } else {
                    segments
                }
            }
            _ => vec![self.clone()],
        }
    }

    /// Point at normalized parameter t in [0,1] (clamped).
    pub fn point_at(&self, t: f64) -> Vec3 {
        let t = if t.is_finite() {
            t.clamp(0.0, 1.0)
        } else {
            0.0
        };
        match self {
            Curve::Line { a, b } => a.lerp(*b, t),
            Curve::Polyline { points, closed } => {
                polyline_point(&polyline_effective(points, *closed), t)
            }
            Curve::Circle { plane, radius } => {
                let th = std::f64::consts::TAU * t;
                plane.point_at(radius * th.cos(), radius * th.sin())
            }
            Curve::Arc {
                plane,
                radius,
                start_angle,
                end_angle,
            } => {
                let th = start_angle + (end_angle - start_angle) * t;
                plane.point_at(radius * th.cos(), radius * th.sin())
            }
            Curve::Nurbs(nc) => nc.point_at(t),
            Curve::PolyCurve(poly) => {
                let (index, local) = poly.segment_parameter(t);
                poly.segments()[index].point_at(local)
            }
        }
    }

    /// Interior parameters at polyline vertices and composite joins.
    pub(crate) fn corner_parameters(&self) -> Vec<f64> {
        match self {
            Curve::Polyline { points, closed } => {
                let points = polyline_effective(points, *closed);
                let (mut distances, length) = cumulative_lengths(&points);
                if length <= EPS {
                    return Vec::new();
                }
                distances.pop();
                distances.into_iter().skip(1).map(|d| d / length).collect()
            }
            Curve::PolyCurve(poly) => {
                let count = poly.segments().len() as f64;
                let mut parameters = Vec::new();
                for (i, segment) in poly.segments().iter().enumerate() {
                    if i > 0 {
                        parameters.push(i as f64 / count);
                    }
                    parameters.extend(
                        segment
                            .corner_parameters()
                            .into_iter()
                            .map(|u| (i as f64 + u) / count),
                    );
                }
                parameters
            }
            _ => Vec::new(),
        }
    }

    /// Unit tangent at t (direction of increasing t). Analytic for
    /// line/polyline/circle/arc, central finite differences (h = 1e-5) for
    /// NURBS. Returns Vec3::ZERO for degenerate curves.
    pub fn tangent_at(&self, t: f64) -> Vec3 {
        let t = if t.is_finite() {
            t.clamp(0.0, 1.0)
        } else {
            0.0
        };
        match self {
            Curve::Line { a, b } => (*b - *a).normalized(),
            Curve::Polyline { points, closed } => {
                polyline_tangent(&polyline_effective(points, *closed), t)
            }
            Curve::Circle { plane, radius } => {
                let th = std::f64::consts::TAU * t;
                ((plane.x_axis * (-th.sin()) + plane.y_axis * th.cos()) * *radius).normalized()
            }
            Curve::Arc {
                plane,
                radius,
                start_angle,
                end_angle,
            } => {
                let sweep = end_angle - start_angle;
                let th = start_angle + sweep * t;
                ((plane.x_axis * (-th.sin()) + plane.y_axis * th.cos()) * (*radius * sweep))
                    .normalized()
            }
            Curve::PolyCurve(poly) => {
                let (index, local) = poly.segment_parameter(t);
                poly.segments()[index].tangent_at(local)
            }
            Curve::Nurbs(_) => {
                let h = 1e-5;
                let a = self.point_at((t - h).max(0.0));
                let b = self.point_at((t + h).min(1.0));
                (b - a).normalized()
            }
        }
    }

    /// Approximate arc length. Exact for line/polyline/circle/arc; NURBS use
    /// a 256-segment chord sum (relative error O(1/256²) ≈ 1e-5 for smooth
    /// curves; underestimates for very wiggly curves).
    pub fn length(&self) -> f64 {
        match self {
            Curve::Line { a, b } => a.distance(*b),
            Curve::Polyline { points, closed } => {
                cumulative_lengths(&polyline_effective(points, *closed)).1
            }
            Curve::Circle { radius, .. } => std::f64::consts::TAU * radius.abs(),
            Curve::Arc {
                radius,
                start_angle,
                end_angle,
                ..
            } => (end_angle - start_angle).abs() * radius.abs(),
            Curve::PolyCurve(poly) => poly.segments().iter().map(Curve::length).sum(),
            Curve::Nurbs(_) => {
                let n = 256;
                let mut acc = 0.0;
                let mut prev = self.point_at(0.0);
                for i in 1..=n {
                    let p = self.point_at(i as f64 / n as f64);
                    acc += prev.distance(p);
                    prev = p;
                }
                acc
            }
        }
    }

    /// Check the defining data and reject collapsed curves without sampling.
    pub fn has_valid_structure(&self) -> bool {
        let valid_placement = |plane: &Plane, radius: f64| {
            radius.is_finite()
                && radius > 0.0
                && plane.origin.is_finite()
                && (plane.x_axis.length_sq() - 1.0).abs() <= 1e-9
                && (plane.y_axis.length_sq() - 1.0).abs() <= 1e-9
                && plane.x_axis.dot(plane.y_axis).abs() <= 1e-9
        };
        match self {
            Self::Line { a, b } => a.is_finite() && b.is_finite() && a != b,
            Self::Polyline { points, closed } => {
                let minimum_points = if *closed { 3 } else { 2 };
                points.len() >= minimum_points
                    && points.iter().all(|point| point.is_finite())
                    && points.windows(2).any(|pair| pair[0] != pair[1])
            }
            Self::Circle { plane, radius } => valid_placement(plane, *radius),
            Self::Arc {
                plane,
                radius,
                start_angle,
                end_angle,
            } => {
                let sweep = end_angle - start_angle;
                valid_placement(plane, *radius) && sweep.is_finite() && sweep != 0.0
            }
            Self::Nurbs(curve) => {
                if !curve.has_valid_data() {
                    return false;
                }
                let extent = curve.knots[curve.control_points.len()] - curve.knots[curve.degree];
                extent.is_finite()
                    && extent > 0.0
                    && curve
                        .control_points
                        .windows(2)
                        .any(|pair| pair[0] != pair[1])
            }
            Self::PolyCurve(curve) => {
                !curve.segments().is_empty()
                    && curve.segments().iter().all(Self::has_valid_structure)
            }
        }
    }

    /// Whether the curve's defining geometry lies in a common plane.
    pub fn is_planar(&self) -> bool {
        match self {
            Curve::Circle { plane, .. } | Curve::Arc { plane, .. } => {
                plane.origin.is_finite() && plane.x_axis.is_finite() && plane.y_axis.is_finite()
            }
            _ => self
                .control_vertices()
                .is_ok_and(|points| crate::ops::points_are_planar(&points)),
        }
    }

    /// Recognize lines and single-span splines whose control vertices lie on their end segment.
    pub fn is_straight_segment(&self) -> bool {
        if let Curve::Line { a, b } = self {
            return a.is_finite() && b.is_finite();
        }
        let Curve::Nurbs(curve) = self else {
            return false;
        };
        let points = &curve.control_points;
        if points.len() < 2 || points.len() != curve.degree.saturating_add(1) {
            return false;
        }
        let origin = points[0];
        let axis = points[points.len() - 1] - origin;
        let length = axis.length();
        if !length.is_finite() || length <= EPS {
            return false;
        }
        let direction = axis / length;
        let tolerance = length * 1e-8 + EPS;
        points.iter().all(|&point| {
            let offset = point - origin;
            let distance = offset.dot(direction);
            (-tolerance..=length + tolerance).contains(&distance)
                && offset.cross(direction).length() <= tolerance
        })
    }

    /// Whether the curve forms a closed loop. Circle: always. Polyline: the
    /// `closed` flag, or first == last (3+ points). Arc: |sweep| >= 2π - eps.
    /// Nurbs: endpoints coincide (relative tolerance). Line: never.
    pub fn is_closed(&self) -> bool {
        match self {
            Curve::Line { .. } => false,
            Curve::Polyline { points, closed } => {
                *closed
                    || (points.len() > 2 && {
                        let scale = BBox::from_points(points).diagonal().max(1.0);
                        points[0].distance(points[points.len() - 1]) < 1e-9 * scale
                    })
            }
            Curve::Circle { .. } => true,
            Curve::Arc {
                start_angle,
                end_angle,
                ..
            } => (end_angle - start_angle).abs() >= std::f64::consts::TAU - 1e-9,
            Curve::PolyCurve(poly) => poly.is_closed(),
            Curve::Nurbs(nc) => {
                let a = nc.point_at(0.0);
                let b = nc.point_at(1.0);
                let scale = BBox::from_points(&nc.control_points).diagonal().max(1.0);
                a.distance(b) < 1e-9 * scale
            }
        }
    }

    /// Polyline approximation with `segments` >= 1 segments.
    ///
    /// Seam rule: **open** curves return `segments + 1` points (t = 0..=1);
    /// **closed** curves return exactly `segments` points at t = i/segments,
    /// i in 0..segments, WITHOUT a duplicated seam point (closure is implicit
    /// by wrapping back to the first point). Points lie exactly on the
    /// analytic curve for circles/arcs (and on the segments of polylines).
    pub fn tessellate(&self, segments: usize) -> Vec<Vec3> {
        let segs = segments.max(1);
        if self.is_closed() {
            (0..segs)
                .map(|i| self.point_at(i as f64 / segs as f64))
                .collect()
        } else {
            (0..=segs)
                .map(|i| self.point_at(i as f64 / segs as f64))
                .collect()
        }
    }

    /// Divide into `n` equal arc-length segments: n+1 points for open curves,
    /// n points for closed curves (without repeating the seam).
    ///
    /// Line/polyline/circle/arc division is exact. NURBS use an adaptive
    /// chord-length table seeded at knot spans. Subdivision targets a maximum
    /// midpoint deviation of 1e-7 of the control-point bounding-box diagonal
    /// (at least 1e-10 model units), with at most 16,385 table samples and
    /// subdivision depth 24.
    /// Polycurves combine their constituent arc lengths with a shared sample budget.
    /// This is a numerical approximation, not a certified error bound; the
    /// subdivision cap can reduce accuracy on extreme weights or dense knots.
    /// Returned points are evaluated on the NURBS, rather than on its chords.
    /// n == 0 returns an empty Vec.
    pub fn divide(&self, n: usize) -> Vec<Vec3> {
        if n == 0 {
            return Vec::new();
        }
        if !matches!(self, Curve::PolyCurve(_) | Curve::Nurbs(_)) {
            return self.tessellate(n);
        }
        let map = array::ArcLengthMap::new(self);
        let total = map.length();
        if !total.is_finite() || total <= 0.0 {
            return if matches!(self, Curve::Nurbs(_)) {
                vec![self.point_at(0.0); if self.is_closed() { n } else { n + 1 }]
            } else {
                self.tessellate(n)
            };
        }
        let count = if self.is_closed() { n } else { n + 1 };
        (0..count)
            .map(|i| map.station(total * (i as f64 / n as f64)).1)
            .collect()
    }

    /// Control vertices of the exact curve representation, in curve order.
    pub fn control_vertices(&self) -> Result<Vec<Vec3>, String> {
        let points = match self {
            Curve::Line { a, b } => vec![*a, *b],
            Curve::Polyline { points, .. } => points.clone(),
            Curve::Nurbs(curve) => curve.control_points.clone(),
            Curve::Circle { plane, radius } => {
                let mut points =
                    arc_to_nurbs(plane, *radius, 0.0, std::f64::consts::TAU).control_points;
                points.pop();
                points
            }
            Curve::Arc {
                plane,
                radius,
                start_angle,
                end_angle,
            } => {
                let sweep = (end_angle - start_angle).abs();
                if !sweep.is_finite() || sweep > std::f64::consts::TAU + 1e-8 {
                    return Err(
                        "ExtractPt supports circular arcs of at most one revolution.".into(),
                    );
                }
                let mut points =
                    arc_to_nurbs(plane, *radius, *start_angle, *end_angle).control_points;
                if self.is_closed() {
                    points.pop();
                }
                points
            }
            Curve::PolyCurve(curve) => {
                let mut points = Vec::new();
                for segment in curve.segments() {
                    points.extend(segment.control_vertices()?);
                }
                points
            }
        };
        if points.iter().any(|point| !point.is_finite()) {
            return Err("ExtractPt requires finite curve control vertices.".into());
        }
        Ok(points)
    }

    /// Move a control vertex by its zero-based index, treating a shared seam as one vertex.
    pub fn with_control_vertex(&self, index: usize, point: Vec3) -> Result<Curve, String> {
        if !point.is_finite() {
            return Err("Enter a finite control point position.".into());
        }
        match self {
            Curve::Line { a, b } => {
                return match index {
                    0 => Ok(Curve::Line { a: point, b: *b }),
                    1 => Ok(Curve::Line { a: *a, b: point }),
                    _ => Err(control_vertex_range(2)),
                };
            }
            Curve::Polyline { points, closed } => {
                if points.len() < 2 {
                    return Err("The polyline needs at least two control points.".into());
                }
                let seam = coincident_curve_endpoints(points);
                let count = points.len() - usize::from(seam);
                if index >= count {
                    return Err(control_vertex_range(count));
                }
                let mut points = points.clone();
                points[index] = point;
                if seam && index == 0 {
                    points[count] = point;
                }
                return Ok(Curve::Polyline {
                    points,
                    closed: *closed,
                });
            }
            _ => {}
        }
        let mut spline = self.control_edit_spline()?.into_owned();
        spline.set_control_vertex(index, point)?;
        Ok(Curve::Nurbs(spline))
    }

    /// Control vertices in edit order, with each shared seam vertex included once.
    pub fn editable_control_vertices(&self) -> Result<Vec<Vec3>, String> {
        let points = match self {
            Curve::Line { a, b } => vec![*a, *b],
            Curve::Polyline { points, .. } => {
                let count = points.len() - usize::from(coincident_curve_endpoints(points));
                points[..count].to_vec()
            }
            _ => {
                let spline = self.control_edit_spline()?;
                let repeated = spline.repeated_control_vertices()?;
                spline.control_points[..spline.control_points.len() - repeated].to_vec()
            }
        };
        if points.len() < 2 || points.iter().any(|point| !point.is_finite()) {
            return Err("The curve needs at least two finite control points.".into());
        }
        Ok(points)
    }

    fn control_edit_spline(&self) -> Result<Cow<'_, NurbsCurve>, String> {
        match self {
            Curve::Nurbs(curve) => Ok(Cow::Borrowed(curve)),
            Curve::Circle { plane, radius } => Ok(Cow::Owned(arc_to_nurbs(
                plane,
                *radius,
                0.0,
                std::f64::consts::TAU,
            ))),
            Curve::Arc {
                plane,
                radius,
                start_angle,
                end_angle,
            } => {
                let sweep = (end_angle - start_angle).abs();
                if !sweep.is_finite() || sweep > std::f64::consts::TAU + 1e-8 {
                    return Err("Edit arcs of at most one revolution.".into());
                }
                Ok(Cow::Owned(arc_to_nurbs(
                    plane,
                    *radius,
                    *start_angle,
                    *end_angle,
                )))
            }
            Curve::PolyCurve(_) => {
                Err("Explode the joined curve to edit a segment's control points.".into())
            }
            _ => Err("Select a spline or a single unjoined curve.".into()),
        }
    }

    /// Join consecutive control vertices into a polyline with the source closure.
    pub fn control_polygon(&self) -> Result<Curve, String> {
        let mut points = self.control_vertices()?;
        let closed = self.is_closed();
        if let Curve::Nurbs(curve) = self {
            let degree = curve.degree;
            if closed
                && degree > 0
                && points.len().saturating_sub(degree) > degree
                && curve.knots.first() != curve.knots.get(degree)
                && points.ends_with(&points[..degree])
            {
                points.truncate(points.len() - degree);
            }
        }
        points.dedup();
        if closed && points.first() == points.last() {
            points.pop();
        }
        let minimum = if closed { 3 } else { 2 };
        if points.len() < minimum {
            return Err("The curve has too few control vertices for a control polygon.".into());
        }
        Ok(Curve::Polyline { points, closed })
    }

    /// Estimated bytes for numeric curve data.
    pub fn approx_byte_size(&self) -> usize {
        match self {
            Curve::Line { .. } => 48,
            Curve::Polyline { points, .. } => points.len() * 24 + 1,
            Curve::Circle { .. } => 80,
            Curve::Arc { .. } => 96,
            Curve::Nurbs(n) => {
                n.control_points.len() * 24 + n.weights.len() * 8 + n.knots.len() * 8 + 8
            }
            Curve::PolyCurve(poly) => poly.segments().iter().map(Curve::approx_byte_size).sum(),
        }
    }

    /// Construct a circle through three noncollinear points.
    pub fn circle_through(points: [Vec3; 3]) -> Result<Curve, String> {
        let (plane, radius) = three_point_circle(points)?;
        Ok(Curve::Circle { plane, radius })
    }

    /// Construct an arc that passes from start to end through its middle point.
    pub fn arc_through(points: [Vec3; 3]) -> Result<Curve, String> {
        let (plane, radius) = three_point_circle(points)?;
        let end = (points[2] - plane.origin) / radius;
        let end_angle = end
            .dot(plane.y_axis)
            .atan2(end.dot(plane.x_axis))
            .rem_euclid(std::f64::consts::TAU);
        if !end_angle.is_finite() || end_angle <= 0.0 || end_angle == std::f64::consts::TAU {
            return Err("The arc endpoints are too close at this model precision.".into());
        }
        Ok(Curve::Arc {
            plane,
            radius,
            start_angle: 0.0,
            end_angle,
        })
    }

    /// Construct an exact quadratic rational ellipse in the given plane.
    pub fn ellipse(plane: &Plane, x_radius: f64, y_radius: f64) -> Curve {
        if x_radius == y_radius {
            return Curve::Circle {
                plane: *plane,
                radius: x_radius,
            };
        }
        Self::elliptic_arc(plane, x_radius, y_radius, 0.0, std::f64::consts::TAU)
    }

    /// Construct an exact rational ellipse span for the given oriented angles.
    pub(crate) fn elliptic_arc(
        plane: &Plane,
        x_radius: f64,
        y_radius: f64,
        start: f64,
        end: f64,
    ) -> Curve {
        let mut span = arc_to_nurbs(&Plane::world_xy(), 1.0, start, end);
        for point in &mut span.control_points {
            *point = plane.point_at(x_radius * point.x, y_radius * point.y);
        }
        Curve::Nurbs(span)
    }

    /// Transform the curve. Defining points are transformed directly.
    /// Circles/arcs stay circles/arcs when the map is conformal in their
    /// plane (rotation/translation/mirror/uniform scale); otherwise they are
    /// converted to an exact rational-quadratic NURBS (the transform of a
    /// circle under any affine map is an ellipse, represented exactly).
    /// Perspective components of `m` are not supported (affine assumed).
    pub fn transformed(&self, m: &Mat4) -> Curve {
        match self {
            Curve::Line { a, b } => Curve::Line {
                a: m.transform_point(*a),
                b: m.transform_point(*b),
            },
            Curve::Polyline { points, closed } => Curve::Polyline {
                points: points.iter().map(|p| m.transform_point(*p)).collect(),
                closed: *closed,
            },
            Curve::Circle { plane, radius } => match conformal_in_plane(m, plane) {
                Some((x_axis, y_axis, s)) => Curve::Circle {
                    plane: Plane {
                        origin: m.transform_point(plane.origin),
                        x_axis,
                        y_axis,
                    },
                    radius: radius * s,
                },
                None => {
                    let nc = arc_to_nurbs(plane, *radius, 0.0, std::f64::consts::TAU);
                    Curve::Nurbs(transform_nurbs(&nc, m))
                }
            },
            Curve::Arc {
                plane,
                radius,
                start_angle,
                end_angle,
            } => match conformal_in_plane(m, plane) {
                Some((x_axis, y_axis, s)) => Curve::Arc {
                    plane: Plane {
                        origin: m.transform_point(plane.origin),
                        x_axis,
                        y_axis,
                    },
                    radius: radius * s,
                    start_angle: *start_angle,
                    end_angle: *end_angle,
                },
                None => {
                    let nc = arc_to_nurbs(plane, *radius, *start_angle, *end_angle);
                    Curve::Nurbs(transform_nurbs(&nc, m))
                }
            },
            Curve::Nurbs(nc) => Curve::Nurbs(transform_nurbs(nc, m)),
            Curve::PolyCurve(poly) => Curve::PolyCurve(poly.transformed(m)),
        }
    }

    /// Axis-aligned bounding box. Exact for lines, polylines, circles and arcs.
    /// NURBS are sampled (128 segments, endpoints included), so their bounds
    /// may miss extrema between samples.
    pub fn bbox(&self) -> BBox {
        match self {
            Curve::Line { a, b } => BBox::from_points([a, b]),
            Curve::Polyline { points, .. } => BBox::from_points(points),
            Curve::Circle { plane, radius } => {
                let r = radius.abs();
                let e = Vec3::new(
                    r * (plane.x_axis.x.powi(2) + plane.y_axis.x.powi(2)).sqrt(),
                    r * (plane.x_axis.y.powi(2) + plane.y_axis.y.powi(2)).sqrt(),
                    r * (plane.x_axis.z.powi(2) + plane.y_axis.z.powi(2)).sqrt(),
                );
                let mut b = BBox::EMPTY;
                b.include(plane.origin - e);
                b.include(plane.origin + e);
                b
            }
            Curve::PolyCurve(poly) => {
                let mut bounds = BBox::EMPTY;
                for segment in poly.segments() {
                    let b = segment.bbox();
                    if !b.is_empty() {
                        bounds.include(b.min);
                        bounds.include(b.max);
                    }
                }
                bounds
            }
            Curve::Arc {
                plane,
                radius,
                start_angle,
                end_angle,
            } => {
                use std::f64::consts::{PI, TAU};

                let mut bounds = BBox::EMPTY;
                bounds.include(self.point_at(0.0));
                bounds.include(self.point_at(1.0));
                let sweep = (end_angle - start_angle).abs();
                if !sweep.is_finite() || sweep == 0.0 {
                    return bounds;
                }

                // Each world coordinate varies as a*cos(t) + b*sin(t), with
                // stationary angles atan2(b, a) and its antipode.
                let (sin, cos) = start_angle.min(*end_angle).sin_cos();
                let first = sin.atan2(cos);
                let (x, y) = (plane.x_axis, plane.y_axis);
                for (a, b) in [(x.x, y.x), (x.y, y.y), (x.z, y.z)] {
                    let peak = b.atan2(a);
                    for angle in [peak, peak + PI] {
                        if (angle - first).rem_euclid(TAU) <= sweep {
                            bounds.include(
                                plane.point_at(radius * angle.cos(), radius * angle.sin()),
                            );
                        }
                    }
                }
                bounds
            }
            Curve::Nurbs(_) => {
                let mut b = BBox::EMPTY;
                for i in 0..=128 {
                    b.include(self.point_at(i as f64 / 128.0));
                }
                b
            }
        }
    }
}

fn length_parameter(table: &[(f64, Vec3, f64)], distance: f64) -> f64 {
    let index = table
        .partition_point(|point| point.2 < distance)
        .clamp(1, table.len() - 1);
    let (t0, _, l0) = table[index - 1];
    let (t1, _, l1) = table[index];
    let fraction = if l1 > l0 {
        ((distance - l0) / (l1 - l0)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    t0 + (t1 - t0) * fraction
}

/// Transform a NURBS curve's control points (weights/knots unchanged) —
/// correct for affine transforms of rational B-splines.
fn transform_nurbs(nc: &NurbsCurve, m: &Mat4) -> NurbsCurve {
    NurbsCurve {
        degree: nc.degree,
        control_points: nc
            .control_points
            .iter()
            .map(|p| m.transform_point(*p))
            .collect(),
        weights: nc.weights.clone(),
        knots: nc.knots.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_2, PI, TAU};

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    #[test]
    fn nurbs_from_points_open_endpoints() {
        let pts = [
            v(0.0, 0.0, 0.0),
            v(1.0, 2.0, 0.0),
            v(3.0, -1.0, 1.0),
            v(4.0, 0.0, 0.0),
        ];
        let nc = NurbsCurve::from_points(&pts, 3, false).unwrap();
        assert_eq!(nc.degree, 3);
        assert_eq!(nc.knots.len(), nc.control_points.len() + nc.degree + 1);
        assert!(nc.point_at(0.0).distance(pts[0]) < 1e-9);
        assert!(nc.point_at(1.0).distance(pts[3]) < 1e-9);
    }

    #[test]
    fn nurbs_degree_clamped() {
        let pts = [v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0), v(2.0, 1.0, 0.0)];
        let nc = NurbsCurve::from_points(&pts, 7, false).unwrap();
        assert_eq!(nc.degree, 2);
        let nc = NurbsCurve::from_points(&pts, 0, false).unwrap();
        assert_eq!(nc.degree, 1);
        assert!(NurbsCurve::from_points(&pts[..1], 3, false).is_none());
        assert!(NurbsCurve::from_points(&[], 3, false).is_none());
    }

    #[test]
    fn nurbs_closed_seam_coincides() {
        let pts = [
            v(1.0, 0.0, 0.0),
            v(0.0, 1.0, 0.0),
            v(-1.0, 0.0, 0.0),
            v(0.0, -1.0, 0.0),
            v(0.5, -0.5, 0.5),
        ];
        let nc = NurbsCurve::from_points(&pts, 3, true).unwrap();
        assert_eq!(nc.knots.len(), nc.control_points.len() + nc.degree + 1);
        let a = nc.point_at(0.0);
        let b = nc.point_at(1.0);
        assert!(a.distance(b) < 1e-9, "seam gap {}", a.distance(b));
        let c = Curve::Nurbs(nc);
        assert!(c.is_closed());
        // Smooth across the seam: tangents match too (C^{degree-1}).
        let t0 = c.tangent_at(0.0);
        let t1 = c.tangent_at(1.0);
        assert!(t0.distance(t1) < 1e-3, "tangent seam {:?} {:?}", t0, t1);
    }

    #[test]
    fn editing_curve_control_vertices_keeps_periodic_and_rational_seams() {
        let vertices = [
            Vec3::new(0., 0., 0.),
            Vec3::new(5., 0., 0.),
            Vec3::new(5., 3., 0.),
            Vec3::new(0., 3., 0.),
        ];
        let source = NurbsCurve::from_points(&vertices, 2, true).unwrap();
        let destination = Vec3::new(-1., 0., 2.);
        let periodic = Curve::Nurbs(source.clone());
        assert_eq!(periodic.editable_control_vertices().unwrap(), vertices);
        let result = periodic.with_control_vertex(0, destination).unwrap();
        assert!(result.is_closed());
        let Curve::Nurbs(edited) = result else {
            panic!("expected NURBS")
        };
        assert_eq!(edited.control_points[0], destination);
        assert_eq!(edited.control_points[vertices.len()], destination);
        assert_eq!(edited.control_points[1..vertices.len()], vertices[1..]);
        assert_eq!(edited.knots, source.knots);
        assert_eq!(edited.weights, source.weights);
        assert!(periodic
            .with_control_vertex(vertices.len(), destination)
            .is_err());

        let circle = Curve::Circle {
            plane: Plane::world_xy(),
            radius: 3.,
        };
        assert_eq!(circle.editable_control_vertices().unwrap().len(), 8);
        let result = circle.with_control_vertex(0, destination).unwrap();
        assert!(result.is_closed());
        assert_eq!(result.point_at(0.), destination);
        assert_eq!(result.point_at(1.), destination);
        let Curve::Nurbs(edited) = result else {
            panic!("expected NURBS")
        };
        assert!((edited.weights[1] - 0.5_f64.sqrt()).abs() < 1e-12);
        assert!(circle.with_control_vertex(8, destination).is_err());

        let polyline = Curve::Polyline {
            points: vertices.into_iter().chain([vertices[0]]).collect(),
            closed: false,
        };
        let result = polyline.with_control_vertex(0, destination).unwrap();
        assert!(result.is_closed());
        assert_eq!(result.control_vertices().unwrap()[4], destination);
    }

    #[test]
    fn nurbs_degree_one_is_polyline() {
        let pts = [v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0), v(1.0, 1.0, 0.0)];
        let nc = NurbsCurve::from_points(&pts, 1, false).unwrap();
        // Degree 1: curve passes through all control points.
        assert!(nc.point_at(0.5).distance(v(1.0, 0.0, 0.0)) < 1e-9);
        assert!(nc.point_at(0.25).distance(v(0.5, 0.0, 0.0)) < 1e-9);
    }

    #[test]
    fn structure_check_rejects_collapsed_curves_and_invalid_knot_domains() {
        let mut spline =
            NurbsCurve::from_points(&[Vec3::ZERO, Vec3::X, Vec3::Y], 2, false).unwrap();
        assert!(Curve::Nurbs(spline.clone()).has_valid_structure());
        spline.knots.fill(0.0);
        assert!(!Curve::Nurbs(spline).has_valid_structure());
        assert!(!Curve::Polyline {
            points: vec![Vec3::ZERO; 3],
            closed: true,
        }
        .has_valid_structure());
        assert!(Curve::Polyline {
            points: vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::ZERO],
            closed: true,
        }
        .has_valid_structure());
    }

    #[test]
    fn nurbs_malformed_knots_no_panic() {
        let nc = NurbsCurve {
            degree: 3,
            control_points: vec![v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0)],
            weights: vec![],
            knots: vec![0.0],
        };
        let p = nc.point_at(0.5);
        assert!(p.is_finite());
        assert!(nc.point_at(0.0).distance(v(0.0, 0.0, 0.0)) < 1e-9);
        assert!(nc.point_at(1.0).distance(v(1.0, 0.0, 0.0)) < 1e-9);
    }

    #[test]
    fn rational_circle_exact() {
        let plane = Plane::world_xy();
        let nc = arc_to_nurbs(&plane, 2.0, 0.0, TAU);
        for i in 0..=100 {
            let p = nc.point_at(i as f64 / 100.0);
            let r = (p.x * p.x + p.y * p.y).sqrt();
            assert!((r - 2.0).abs() < 1e-9, "radius {} at {}", r, i);
        }
        assert!(nc.point_at(0.0).distance(v(2.0, 0.0, 0.0)) < 1e-9);
    }

    #[test]
    fn line_eval() {
        let c = Curve::Line {
            a: v(1.0, 0.0, 0.0),
            b: v(3.0, 0.0, 0.0),
        };
        assert!(c.point_at(0.5).distance(v(2.0, 0.0, 0.0)) < 1e-12);
        assert!(c.tangent_at(0.3).distance(Vec3::X) < 1e-12);
        assert!((c.length() - 2.0).abs() < 1e-12);
        assert!(!c.is_closed());
        // Clamping.
        assert!(c.point_at(2.0).distance(v(3.0, 0.0, 0.0)) < 1e-12);
        assert!(c.point_at(-1.0).distance(v(1.0, 0.0, 0.0)) < 1e-12);
    }

    #[test]
    fn polyline_chord_length_param() {
        // Segments of length 3 and 1: midpoint of param is at distance 2.
        let c = Curve::Polyline {
            points: vec![v(0.0, 0.0, 0.0), v(3.0, 0.0, 0.0), v(3.0, 1.0, 0.0)],
            closed: false,
        };
        assert!((c.length() - 4.0).abs() < 1e-12);
        assert!(c.point_at(0.5).distance(v(2.0, 0.0, 0.0)) < 1e-12);
        assert!(c.point_at(1.0).distance(v(3.0, 1.0, 0.0)) < 1e-12);
        assert!(c.tangent_at(0.9).distance(Vec3::Y) < 1e-12);
    }

    #[test]
    fn polyline_closed_semantics() {
        let sq = vec![
            v(0.0, 0.0, 0.0),
            v(1.0, 0.0, 0.0),
            v(1.0, 1.0, 0.0),
            v(0.0, 1.0, 0.0),
        ];
        let c = Curve::Polyline {
            points: sq.clone(),
            closed: true,
        };
        assert!(c.is_closed());
        assert!((c.length() - 4.0).abs() < 1e-12);
        assert!(c.point_at(1.0).distance(v(0.0, 0.0, 0.0)) < 1e-12);
        // Unflagged but first == last also reads as closed.
        let mut loopy = sq.clone();
        loopy.push(sq[0]);
        let c2 = Curve::Polyline {
            points: loopy,
            closed: false,
        };
        assert!(c2.is_closed());
        assert!((c2.length() - 4.0).abs() < 1e-12);
        // Open square is open.
        let c3 = Curve::Polyline {
            points: sq,
            closed: false,
        };
        assert!(!c3.is_closed());
        assert!((c3.length() - 3.0).abs() < 1e-12);
    }

    #[test]
    fn polyline_degenerate_no_panic() {
        let c = Curve::Polyline {
            points: vec![],
            closed: true,
        };
        assert_eq!(c.point_at(0.5), Vec3::ZERO);
        assert_eq!(c.length(), 0.0);
        let c = Curve::Polyline {
            points: vec![v(1.0, 1.0, 1.0); 4],
            closed: true,
        };
        assert!(c.point_at(0.7).distance(v(1.0, 1.0, 1.0)) < 1e-12);
        assert_eq!(c.tangent_at(0.5), Vec3::ZERO);
    }

    #[test]
    fn circle_eval_exact() {
        let c = Curve::Circle {
            plane: Plane::world_xy(),
            radius: 2.0,
        };
        assert!(c.is_closed());
        assert!((c.length() - TAU * 2.0).abs() < 1e-12);
        assert!(c.point_at(0.25).distance(v(0.0, 2.0, 0.0)) < 1e-12);
        assert!(c.tangent_at(0.0).distance(Vec3::Y) < 1e-12);
    }

    #[test]
    fn arc_eval_and_closure() {
        let c = Curve::Arc {
            plane: Plane::world_xy(),
            radius: 1.0,
            start_angle: 0.0,
            end_angle: PI,
        };
        assert!(!c.is_closed());
        assert!((c.length() - PI).abs() < 1e-12);
        assert!(c.point_at(1.0).distance(v(-1.0, 0.0, 0.0)) < 1e-12);
        assert!(c.point_at(0.5).distance(v(0.0, 1.0, 0.0)) < 1e-12);
        // Reversed sweep tangent points the other way.
        let r = Curve::Arc {
            plane: Plane::world_xy(),
            radius: 1.0,
            start_angle: PI,
            end_angle: 0.0,
        };
        assert!(r.tangent_at(0.5).distance(-c.tangent_at(0.5)) < 1e-9);
        let full = Curve::Arc {
            plane: Plane::world_xy(),
            radius: 1.0,
            start_angle: FRAC_PI_2,
            end_angle: FRAC_PI_2 + TAU,
        };
        assert!(full.is_closed());
    }

    #[test]
    fn tessellate_seam_rules() {
        let circle = Curve::Circle {
            plane: Plane::world_xy(),
            radius: 1.0,
        };
        let pts = circle.tessellate(8);
        assert_eq!(pts.len(), 8); // closed: no seam duplicate
        for p in &pts {
            assert!((p.length() - 1.0).abs() < 1e-12); // exactly on circle
        }
        assert!(pts[0].distance(pts[7]) > 1e-6);

        let line = Curve::Line {
            a: Vec3::ZERO,
            b: Vec3::X,
        };
        assert_eq!(line.tessellate(8).len(), 9); // open: segments+1
        assert_eq!(line.tessellate(0).len(), 2); // clamped to >= 1 segment

        let arc = Curve::Arc {
            plane: Plane::world_xy(),
            radius: 1.0,
            start_angle: 0.0,
            end_angle: PI,
        };
        let apts = arc.tessellate(4);
        assert_eq!(apts.len(), 5);
        for p in &apts {
            assert!((p.length() - 1.0).abs() < 1e-12); // exactly on arc
        }
    }

    #[test]
    fn divide_counts() {
        let circle = Curve::Circle {
            plane: Plane::world_xy(),
            radius: 1.0,
        };
        assert_eq!(circle.divide(6).len(), 6);
        let line = Curve::Line {
            a: Vec3::ZERO,
            b: Vec3::X,
        };
        assert_eq!(line.divide(6).len(), 7);
        assert!(line.divide(0).is_empty());
        // Evenly spaced by parameter.
        let d = line.divide(4);
        assert!(d[1].distance(v(0.25, 0.0, 0.0)) < 1e-12);
    }

    #[test]
    fn divide_nurbs_follows_length_instead_of_knot_parameter_or_rational_speed() {
        let uneven = Curve::Nurbs(
            NurbsCurve::from_points(
                &[v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0), v(11.0, 0.0, 0.0)],
                1,
                false,
            )
            .unwrap(),
        );
        let points = uneven.divide(2);
        assert_eq!(points.len(), 3);
        assert!(points[1].distance(v(5.5, 0.0, 0.0)) < 1e-12);
        // A collinear rational curve has zero curvature, but its parameter
        // speed varies. A curvature-only table would place the midpoint wrong.
        let weighted = Curve::Nurbs(NurbsCurve {
            degree: 1,
            control_points: vec![Vec3::ZERO, v(11.0, 0.0, 0.0)],
            weights: vec![1.0, 20.0],
            knots: vec![0.0, 0.0, 1.0, 1.0],
        });
        for (i, point) in weighted.divide(11).iter().enumerate() {
            assert!(
                point.distance(v(i as f64, 0.0, 0.0)) < 2e-6,
                "{i}: {point:?}"
            );
        }
        assert!(weighted.divide(0).is_empty());
    }

    #[test]
    fn divide_weighted_nurbs_circle_matches_independent_analytic_arc_lengths() {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let quarter = Curve::Nurbs(NurbsCurve {
            degree: 2,
            control_points: vec![Vec3::X, v(1.0, 1.0, 0.0), Vec3::Y],
            weights: vec![1.0, w, 1.0],
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        });
        for (i, point) in quarter.divide(8).iter().enumerate() {
            let angle = i as f64 * std::f64::consts::FRAC_PI_2 / 8.0;
            assert!(point.distance(v(angle.cos(), angle.sin(), 0.0)) < 2e-7);
            assert!((point.length() - 1.0).abs() < 1e-12);
        }
        let circle = Curve::Nurbs(NurbsCurve {
            degree: 2,
            control_points: vec![
                Vec3::X,
                v(1.0, 1.0, 0.0),
                Vec3::Y,
                v(-1.0, 1.0, 0.0),
                -Vec3::X,
                v(-1.0, -1.0, 0.0),
                -Vec3::Y,
                v(1.0, -1.0, 0.0),
                Vec3::X,
            ],
            weights: vec![1.0, w, 1.0, w, 1.0, w, 1.0, w, 1.0],
            knots: vec![
                0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
            ],
        });
        let points = circle.divide(16);
        assert_eq!(points.len(), 16);
        for (i, point) in points.iter().enumerate() {
            let angle = i as f64 * std::f64::consts::TAU / 16.0;
            assert!(point.distance(v(angle.cos(), angle.sin(), 0.0)) < 5e-7);
        }
    }

    #[test]
    fn nurbs_division_sampling_is_bounded_and_degenerate_curves_are_finite() {
        let curve = NurbsCurve {
            degree: 2,
            control_points: vec![Vec3::ZERO, v(1e6, -1e6, 0.0), Vec3::X],
            weights: vec![1e-12, 1e12, 1e-12],
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        };
        assert!(curve.arc_length_table(16_385).len() <= 16_385);
        let degenerate = Curve::Nurbs(NurbsCurve::from_points(&[Vec3::X; 4], 3, false).unwrap());
        assert!(degenerate
            .divide(4)
            .iter()
            .all(|p| p.distance(Vec3::X) < 1e-12));
    }

    #[test]
    fn transform_circle_rigid_stays_circle() {
        let c = Curve::Circle {
            plane: Plane::world_xy(),
            radius: 1.5,
        };
        let m = Mat4::translation(v(1.0, 2.0, 3.0))
            * Mat4::rotation_axis(Vec3::ZERO, v(1.0, 1.0, 0.0), 0.7);
        match c.transformed(&m) {
            Curve::Circle { plane, radius } => {
                assert!((radius - 1.5).abs() < 1e-9);
                assert!(plane.origin.distance(v(1.0, 2.0, 3.0)) < 1e-9);
            }
            other => panic!("expected Circle, got {:?}", other),
        }
        // Uniform scale keeps circle, scales radius.
        let s = Mat4::scaling_uniform(Vec3::ZERO, 2.0);
        match c.transformed(&s) {
            Curve::Circle { radius, .. } => assert!((radius - 3.0).abs() < 1e-9),
            other => panic!("expected Circle, got {:?}", other),
        }
    }

    #[test]
    fn transform_circle_nonuniform_becomes_exact_ellipse() {
        let c = Curve::Circle {
            plane: Plane::world_xy(),
            radius: 1.0,
        };
        let m = Mat4::scaling(v(3.0, 1.0, 1.0));
        let e = c.transformed(&m);
        match &e {
            Curve::Nurbs(_) => {}
            other => panic!("expected Nurbs, got {:?}", other),
        }
        // Every point satisfies the ellipse equation (x/3)^2 + y^2 = 1 exactly.
        for i in 0..=64 {
            let p = e.point_at(i as f64 / 64.0);
            let val = (p.x / 3.0).powi(2) + p.y * p.y;
            assert!(
                (val - 1.0).abs() < 1e-9,
                "ellipse deviation {} at {}",
                val,
                i
            );
        }
        assert!(e.is_closed());
    }

    #[test]
    fn transform_polyline_and_line() {
        let m = Mat4::translation(v(0.0, 0.0, 5.0));
        let c = Curve::Polyline {
            points: vec![v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.0)],
            closed: false,
        };
        match c.transformed(&m) {
            Curve::Polyline { points, closed } => {
                assert!(!closed);
                assert!(points[1].distance(v(1.0, 0.0, 5.0)) < 1e-12);
            }
            other => panic!("expected Polyline, got {:?}", other),
        }
    }

    #[test]
    fn three_points_define_a_tilted_circle_and_choose_the_long_arc() {
        let plane = Plane::from_normal(Vec3::new(4.0, 5.0, 6.0), Vec3::new(1.0, 2.0, 3.0));
        let points = [
            plane.point_at(3.0, 0.0),
            plane.point_at(-3.0, 0.0),
            plane.point_at(0.0, 3.0),
        ];
        let Curve::Circle {
            plane: circle,
            radius,
        } = Curve::circle_through(points).unwrap()
        else {
            panic!("expected circle");
        };
        assert!(circle.origin.distance(plane.origin) < 1e-12);
        assert!((radius - 3.0).abs() < 1e-12);
        let arc = Curve::arc_through(points).unwrap();
        assert!(arc.point_at(0.0).distance(points[0]) < 1e-12);
        assert!(arc.point_at(2.0 / 3.0).distance(points[1]) < 1e-12);
        assert!(arc.point_at(1.0).distance(points[2]) < 1e-12);
        assert!((arc.length() - 4.5 * std::f64::consts::PI).abs() < 1e-12);
    }

    #[test]
    fn three_point_curves_reject_repeated_or_collinear_points() {
        assert!(Curve::circle_through([Vec3::ZERO, Vec3::ZERO, Vec3::Y]).is_err());
        assert!(Curve::arc_through([Vec3::ZERO, Vec3::X, Vec3::X * 2.0]).is_err());
    }

    #[test]
    fn exact_ellipse_evaluates_in_its_plane() {
        let plane = Plane::from_normal(Vec3::new(3.0, 7.0, -2.0), Vec3::new(1.0, 2.0, 3.0));
        let ellipse = Curve::ellipse(&plane, 5.0, 2.0);
        assert!(matches!(ellipse, Curve::Nurbs(_)));
        assert!(ellipse.is_closed());
        for i in 0..=20 {
            let delta = ellipse.point_at(i as f64 / 20.0) - plane.origin;
            let x = delta.dot(plane.x_axis) / 5.0;
            let y = delta.dot(plane.y_axis) / 2.0;
            assert!(delta.dot(plane.normal()).abs() < 1e-12);
            assert!((x * x + y * y - 1.0).abs() < 1e-12);
        }
    }

    #[test]
    fn bbox_arc_crosses_the_seam_in_either_direction() {
        let a = TAU - PI / 3.0;
        let b = TAU + PI / 6.0;
        for (start_angle, end_angle) in [(a, b), (b, a)] {
            let bounds = Curve::Arc {
                plane: Plane::world_xy(),
                radius: 100.0,
                start_angle,
                end_angle,
            }
            .bbox();
            assert!(bounds.min.distance(v(50.0, -50.0 * 3.0_f64.sqrt(), 0.0)) < 1e-12);
            assert!(bounds.max.distance(v(100.0, 50.0, 0.0)) < 1e-12);
        }
    }

    #[test]
    fn bbox_tilted_arc_has_an_interior_z_extremum() {
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let plane = Plane {
            origin: v(2.0, -3.0, 4.0),
            x_axis: v(s, 0.0, s),
            y_axis: v(-0.5, s, 0.5),
        };
        let bounds = Curve::Arc {
            plane,
            radius: 2.0,
            start_angle: 0.0,
            end_angle: FRAC_PI_2,
        }
        .bbox();
        let max = plane.origin + v(2.0 * s, 2.0 * s, 3.0_f64.sqrt());
        assert!(bounds.max.distance(max) < 1e-12);
        assert!(bounds.min.distance(plane.origin + v(-1.0, 0.0, 1.0)) < 1e-12);
    }

    #[test]
    fn bbox_circle_exact_tilted() {
        let plane = Plane::from_normal(v(0.0, 0.0, 1.0), v(0.0, 1.0, 1.0));
        let c = Curve::Circle { plane, radius: 2.0 };
        let bb = c.bbox();
        // Compare against dense sampling.
        let mut sampled = BBox::EMPTY;
        for i in 0..4096 {
            sampled.include(c.point_at(i as f64 / 4096.0));
        }
        assert!(bb.min.distance(sampled.min) < 1e-4);
        assert!(bb.max.distance(sampled.max) < 1e-4);
    }

    #[test]
    fn nurbs_length_accuracy() {
        // Half circle as NURBS-ish: use arc_to_nurbs and compare lengths.
        let nc = arc_to_nurbs(&Plane::world_xy(), 1.0, 0.0, PI);
        let c = Curve::Nurbs(nc);
        assert!((c.length() - PI).abs() / PI < 1e-3);
    }

    #[test]
    fn serde_roundtrip() {
        let c = Curve::Nurbs(
            NurbsCurve::from_points(
                &[v(0.0, 0.0, 0.0), v(1.0, 1.0, 0.0), v(2.0, 0.0, 0.0)],
                2,
                false,
            )
            .unwrap(),
        );
        let s = serde_json::to_string(&c).unwrap();
        let back: Curve = serde_json::from_str(&s).unwrap();
        assert_eq!(c, back);
    }
}
