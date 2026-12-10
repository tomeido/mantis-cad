//! Three-dimensional curve intersections and angle sectors between straight segments.

use super::{arc_to_nurbs, cumulative_lengths, polyline_effective, trim, Curve};
use crate::{BBox, Plane, Vec3};
use std::f64::consts::{PI, TAU};

const MAX_SPANS: usize = 4096;
const MAX_PAIRS: usize = 2_000_000;
const MAX_EVENTS: usize = 8192;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CurveIntersection {
    Point {
        position: Vec3,
        a: f64,
        b: f64,
    },
    Overlap {
        /// The interval on the first curve is increasing. The second interval
        /// follows the same traversal and may therefore be decreasing.
        a: [f64; 2],
        b: [f64; 2],
    },
}

/// The plane and angle sectors formed by extending two coplanar straight segments.
pub struct IntersectingLines {
    plane: Plane,
    starts_and_ends: [[Vec3; 2]; 2],
    directions: [Vec3; 2],
}

impl IntersectingLines {
    pub fn new(first: &Curve, second: &Curve) -> Result<Self, &'static str> {
        if !first.is_straight_segment() || !second.is_straight_segment() {
            return Err("Select two straight curve segments to measure an angle.");
        }
        let [a, b] = [first, second].map(|curve| [curve.point_at(0.0), curve.point_at(1.0)]);
        let lengths = [a[0].distance(a[1]), b[0].distance(b[1])];
        if !lengths
            .into_iter()
            .all(|length| length.is_finite() && length > 1e-9)
        {
            return Err("Both lines must have distinct, finite endpoints.");
        }
        let u = (a[1] - a[0]) / lengths[0];
        let v = (b[1] - b[0]) / lengths[1];
        let cross = u.cross(v);
        let sine = cross.length();
        if sine <= 1e-9 {
            return Err("Parallel lines do not define a unique angle apex.");
        }
        let normal = cross / sine;
        let difference = b[0] - a[0];
        let tolerance = lengths[0].max(lengths[1]).max(1.0) * 1e-8;
        if difference.dot(normal).abs() > tolerance {
            return Err("The selected lines are skew. Choose coplanar lines.");
        }
        let distance = difference.cross(v).dot(normal) / sine;
        let apex = a[0] + u * distance;
        if !apex.is_finite() {
            return Err("The line intersection exceeds the finite model coordinate range.");
        }
        let plane = Plane {
            origin: apex,
            x_axis: u,
            y_axis: normal.cross(u),
        };
        Ok(Self {
            plane,
            starts_and_ends: [a, b],
            directions: [u, v],
        })
    }

    pub fn plane(&self) -> Plane {
        self.plane
    }

    /// Return a point on each ray bounding the sector that contains the placement.
    pub fn sector_rays(&self, placement: Vec3) -> Result<[Vec3; 2], &'static str> {
        let apex = self.plane.origin;
        let [u, v] = self.directions;
        let normal = self.plane.normal();
        let relative = placement - apex;
        let coefficients = [relative.cross(v).dot(normal), u.cross(relative).dot(normal)];
        if !coefficients
            .into_iter()
            .all(|value| value.is_finite() && value.abs() > 1e-9)
        {
            return Err("Place the dimension inside one angle between the lines.");
        }
        let radius = relative
            .dot(self.plane.x_axis)
            .hypot(relative.dot(self.plane.y_axis));
        let ray = |index: usize| {
            let direction = self.directions[index] * coefficients[index].signum();
            self.starts_and_ends[index]
                .into_iter()
                .filter(|point| (*point - apex).dot(direction) > 1e-9)
                .min_by(|a, b| apex.distance(*a).total_cmp(&apex.distance(*b)))
                .unwrap_or(apex + direction * radius)
        };
        Ok([ray(0), ray(1)])
    }
}

type Pole = (Vec3, f64);

#[derive(Clone)]
struct Patch {
    poles: Vec<Pole>,
    range: [f64; 2],
    bounds: BBox,
}

impl Patch {
    fn new(poles: Vec<Pole>, range: [f64; 2]) -> Self {
        let bounds = BBox::from_points(poles.iter().map(|(point, _)| point));
        Self {
            poles,
            range,
            bounds,
        }
    }

    fn halves(mut self) -> [Self; 2] {
        let mut left = vec![self.poles[0]];
        let mut right = vec![*self.poles.last().unwrap()];
        for count in (1..self.poles.len()).rev() {
            for i in 0..count {
                let (a, wa) = self.poles[i];
                let (b, wb) = self.poles[i + 1];
                let weight = wa + wb;
                self.poles[i] = (a.lerp(b, wb / weight), weight * 0.5);
            }
            left.push(self.poles[0]);
            right.push(self.poles[count - 1]);
        }
        right.reverse();
        let [start, end] = self.range;
        let mid = (start + end) * 0.5;
        [Self::new(left, [start, mid]), Self::new(right, [mid, end])]
    }

    fn width(&self) -> f64 {
        let delta = self.bounds.max - self.bounds.min;
        delta.x.max(delta.y).max(delta.z)
    }

    fn ends(&self) -> [Vec3; 2] {
        [self.poles[0].0, self.poles.last().unwrap().0]
    }

    fn line_fraction(&self, chord_fraction: f64) -> f64 {
        let w0 = self.poles[0].1;
        let w1 = self.poles[1].1;
        let f = chord_fraction.clamp(0.0, 1.0);
        f * w0 / (f * w0 + (1.0 - f) * w1)
    }

    fn middle(&self) -> Vec3 {
        self.clone().halves()[1].poles[0].0
    }
}

#[derive(Clone, Copy)]
struct Circular {
    plane: Plane,
    start: f64,
    sweep: f64,
    radius: f64,
}

impl Circular {
    fn angle(&self, point: Vec3) -> f64 {
        // A negative radius is an angular shift of π.
        let delta = (point - self.plane.origin) * self.radius.signum();
        delta
            .dot(self.plane.y_axis)
            .atan2(delta.dot(self.plane.x_axis))
    }

    fn fraction(&self, point: Vec3) -> f64 {
        ((self.angle(point) - self.start + PI).rem_euclid(TAU) - PI) / self.sweep
    }
}

struct Span {
    patch: Patch,
    domain: [f64; 2],
    circle: Option<Circular>,
}

impl Span {
    fn parameter(&self, fraction: f64, point: Vec3) -> f64 {
        let fraction = self
            .circle
            .map_or(fraction, |circle| circle.fraction(point));
        self.domain_parameter(fraction)
    }

    fn domain_parameter(&self, fraction: f64) -> f64 {
        self.domain[0] + (self.domain[1] - self.domain[0]) * fraction.clamp(0.0, 1.0)
    }
}

fn span(poles: Vec<Pole>, domain: [f64; 2]) -> Span {
    Span {
        patch: Patch::new(poles, [0.0, 1.0]),
        domain,
        circle: None,
    }
}

fn append_spans(curve: &Curve, domain: [f64; 2], result: &mut Vec<Span>) -> Result<(), String> {
    let map = |u: f64| domain[0] + u * (domain[1] - domain[0]);
    match curve {
        Curve::Line { a, b } => {
            if a != b {
                result.push(span(vec![(*a, 1.0), (*b, 1.0)], domain));
            }
        }
        Curve::Polyline { points, closed } => {
            if points.len() > MAX_SPANS + 1 || points.iter().any(|p| !p.is_finite()) {
                return Err(
                    "Intersection polyline is too large or contains invalid points.".into(),
                );
            }
            let points = polyline_effective(points, *closed);
            let (distances, length) = cumulative_lengths(&points);
            if !length.is_finite() {
                return Err("Intersection polyline length is outside the numeric range.".into());
            }
            for (points, distances) in points.windows(2).zip(distances.windows(2)) {
                if distances[1] > distances[0] {
                    result.push(span(
                        vec![(points[0], 1.0), (points[1], 1.0)],
                        [map(distances[0] / length), map(distances[1] / length)],
                    ));
                }
            }
        }
        Curve::Circle { plane, radius } => {
            append_arc(*plane, *radius, 0.0, TAU, domain, result)?;
        }
        Curve::Arc {
            plane,
            radius,
            start_angle,
            end_angle,
        } => {
            append_arc(*plane, *radius, *start_angle, *end_angle, domain, result)?;
        }
        Curve::Nurbs(nurbs) => {
            let degree = nurbs.degree;
            let count = nurbs.control_points.len();
            if !(1..=64).contains(&degree)
                || !(degree + 1..=MAX_SPANS + 64).contains(&count)
                || nurbs.knots.len() != count + degree + 1
                || nurbs.weights.len() != count
                || !nurbs.knots.windows(2).all(|w| w[0] <= w[1])
                || nurbs.knots.iter().any(|u| !u.is_finite())
                || nurbs.weights.iter().any(|&w| !w.is_finite() || w <= 0.0)
            {
                return Err("Intersection requires a valid, bounded NURBS curve.".into());
            }
            let start = nurbs.knots[degree];
            let length = nurbs.knots[count] - start;
            if !length.is_finite() || length <= 0.0 {
                return Err("Intersection requires a finite NURBS knot domain.".into());
            }
            for i in degree..count {
                let (lo, hi) = (nurbs.knots[i], nurbs.knots[i + 1]);
                if lo == hi {
                    continue;
                }
                // Only p+1 poles affect this knot interval. Clamping this
                // local B-spline yields one exact rational Bézier span.
                let mut knots = nurbs.knots[i - degree..=i + degree + 1].to_vec();
                let weights = &nurbs.weights[i - degree..=i];
                let max_weight = weights.iter().copied().fold(0.0_f64, f64::max);
                let mut poles = nurbs.control_points[i - degree..=i]
                    .iter()
                    .copied()
                    .zip(weights.iter().map(|weight| weight / max_weight))
                    .collect();
                trim::clamp_knot(&mut knots, &mut poles, degree, lo)?;
                trim::clamp_knot(&mut knots, &mut poles, degree, hi)?;
                let first = knots.partition_point(|&k| k < lo);
                result.push(span(
                    poles[first..=first + degree].to_vec(),
                    [map((lo - start) / length), map((hi - start) / length)],
                ));
            }
        }
        Curve::PolyCurve(poly) => {
            let count = poly.segments().len() as f64;
            for (i, part) in poly.segments().iter().enumerate() {
                append_spans(
                    part,
                    [map(i as f64 / count), map((i + 1) as f64 / count)],
                    result,
                )?;
            }
        }
    }
    if result.len() > MAX_SPANS {
        return Err(format!(
            "Intersection accepts at most {MAX_SPANS} spans per curve."
        ));
    }
    Ok(())
}

fn append_arc(
    plane: Plane,
    radius: f64,
    start: f64,
    end: f64,
    domain: [f64; 2],
    result: &mut Vec<Span>,
) -> Result<(), String> {
    let sweep = end - start;
    if !sweep.is_finite()
        || !radius.is_finite()
        || sweep.abs() > TAU + 1e-10
        || (plane.x_axis.length() - 1.0).abs() > 1e-9
        || (plane.y_axis.length() - 1.0).abs() > 1e-9
        || plane.x_axis.dot(plane.y_axis).abs() > 1e-9
    {
        return Err("Intersection requires a valid circular arc of at most one revolution.".into());
    }
    if sweep.abs() < crate::math::EPS || radius.abs() < crate::math::EPS {
        return Ok(());
    }
    let nurbs = arc_to_nurbs(&plane, radius, start, end);
    let count = (nurbs.control_points.len() - 1) / 2;
    let step = sweep / count as f64;
    let map = |i: usize| domain[0] + (domain[1] - domain[0]) * i as f64 / count as f64;
    for i in 0..count {
        let poles = (2 * i..=2 * i + 2)
            .map(|j| (nurbs.control_points[j], nurbs.weights[j]))
            .collect();
        let mut piece = span(poles, [map(i), map(i + 1)]);
        piece.circle = Some(Circular {
            plane,
            radius,
            start: start + i as f64 * step,
            sweep: step,
        });
        result.push(piece);
    }
    Ok(())
}

fn prepared(curve: &Curve) -> Result<Vec<Span>, String> {
    let mut spans = Vec::new();
    append_spans(curve, [0.0, 1.0], &mut spans)?;
    if spans.is_empty()
        || spans
            .iter()
            .flat_map(|s| &s.patch.poles)
            .any(|&(point, weight)| {
                !point.is_finite()
                    || point.x.abs().max(point.y.abs()).max(point.z.abs()) > 1e100
                    || !weight.is_finite()
                    || weight <= 0.0
            })
    {
        return Err("Intersection requires a nondegenerate curve of finite geometry.".into());
    }
    Ok(spans)
}

fn disjoint(a: BBox, b: BBox, epsilon: f64) -> bool {
    a.max.x + epsilon < b.min.x
        || b.max.x + epsilon < a.min.x
        || a.max.y + epsilon < b.min.y
        || b.max.y + epsilon < a.min.y
        || a.max.z + epsilon < b.min.z
        || b.max.z + epsilon < a.min.z
}

// Test projections of both convex hulls on the two axes normal to a chord.
// This rejects long, nearby parallel spans even if their axis-aligned boxes overlap.
fn separated_along_chord(a: &Patch, b: &Patch, epsilon: f64) -> bool {
    let [start, end] = a.ends();
    if start.distance(end) <= epsilon {
        return false;
    }
    let plane = Plane::from_normal(start, end - start);
    [plane.x_axis, plane.y_axis].into_iter().any(|axis| {
        let projection = |patch: &Patch| {
            patch
                .poles
                .iter()
                .map(|&(p, _)| (p - start).dot(axis))
                .fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], v| {
                    [lo.min(v), hi.max(v)]
                })
        };
        let [a0, a1] = projection(a);
        let [b0, b1] = projection(b);
        a1 + epsilon < b0 || b1 + epsilon < a0
    })
}

fn point(a: &Span, b: &Span, ta: f64, tb: f64, pa: Vec3, pb: Vec3) -> CurveIntersection {
    CurveIntersection::Point {
        position: pa.lerp(pb, 0.5),
        a: a.parameter(ta, pa),
        b: b.parameter(tb, pb),
    }
}

fn overlap(a: &Span, b: &Span, ta: [f64; 2], tb: [f64; 2]) -> CurveIntersection {
    let [t0, t1] = ta;
    let [u0, u1] = tb;
    let (ta, tb) = if t0 <= t1 {
        (ta, tb)
    } else {
        ([t1, t0], [u1, u0])
    };
    CurveIntersection::Overlap {
        a: ta.map(|t| a.domain_parameter(t)),
        b: tb.map(|t| b.domain_parameter(t)),
    }
}

fn line_intersection(a: &Span, b: &Span, epsilon: f64) -> Option<CurveIntersection> {
    let [pa, qa] = a.patch.ends();
    let [pb, qb] = b.patch.ends();
    let (da, db, delta) = (qa - pa, qb - pb, pb - pa);
    let (la, lb) = (da.length(), db.length());
    if la <= epsilon || lb <= epsilon {
        return None;
    }
    let (u, v) = (da / la, db / lb);
    let normal = u.cross(v);
    let den = normal.length_sq();
    if den <= 1e-28 {
        if delta.cross(u).length() > epsilon || (qb - pa).cross(u).length() > epsilon {
            return None;
        }
        let (p, q) = (delta.dot(u), (qb - pa).dot(u));
        let (lo, hi) = (p.min(q).max(0.0), p.max(q).min(la));
        if hi + epsilon < lo {
            return None;
        }
        let b_at = |t: f64| (t - p) * u.dot(v) / lb;
        if hi - lo <= epsilon {
            let ta = ((lo + hi) * 0.5 / la).clamp(0.0, 1.0);
            let tb = b_at(ta * la).clamp(0.0, 1.0);
            return Some(point(
                a,
                b,
                a.patch.line_fraction(ta),
                b.patch.line_fraction(tb),
                pa.lerp(qa, ta),
                pb.lerp(qb, tb),
            ));
        }
        return Some(overlap(
            a,
            b,
            [lo / la, hi / la].map(|t| a.patch.line_fraction(t)),
            [b_at(lo), b_at(hi)].map(|t| b.patch.line_fraction(t)),
        ));
    }
    let ta = delta.cross(v).dot(normal) / (den * la);
    let tb = delta.cross(u).dot(normal) / (den * lb);
    if ta < -epsilon / la
        || ta > 1.0 + epsilon / la
        || tb < -epsilon / lb
        || tb > 1.0 + epsilon / lb
    {
        return None;
    }
    let (ta, tb) = (ta.clamp(0.0, 1.0), tb.clamp(0.0, 1.0));
    let (pa, pb) = (pa.lerp(qa, ta), pb.lerp(qb, tb));
    (pa.distance(pb) <= epsilon).then(|| {
        point(
            a,
            b,
            a.patch.line_fraction(ta),
            b.patch.line_fraction(tb),
            pa,
            pb,
        )
    })
}

fn arc_parameter(span: &Span, circle: Circular, point: Vec3, epsilon: f64) -> Option<f64> {
    let parameter = circle.fraction(point);
    let slack = epsilon / (circle.radius * circle.sweep).abs();
    ((-slack..=1.0 + slack).contains(&parameter)).then(|| span.domain_parameter(parameter))
}

fn radial_roots(radius: f64, nearest: f64, offset: f64, epsilon: f64) -> [Option<f64>; 2] {
    let gap = radius - nearest;
    if gap < -epsilon {
        [None, None]
    } else if gap <= epsilon {
        [Some(offset), None]
    } else {
        let half = (gap * (radius + nearest)).sqrt();
        [Some(offset - half), Some(offset + half)]
    }
}

fn line_arc(
    line: &Span,
    arc: &Span,
    flipped: bool,
    epsilon: f64,
    out: &mut Vec<CurveIntersection>,
) {
    let circle = arc.circle.unwrap();
    let [start, end] = line.patch.ends();
    let dir = end - start;
    let length = dir.length();
    if length <= epsilon {
        return;
    }
    let unit = dir / length;
    let normal = circle.plane.normal();
    let delta = start - circle.plane.origin;
    let height = delta.dot(normal);
    let slope = unit.dot(normal);
    let radius = circle.radius.abs();
    let roots = if slope.abs() * length > epsilon {
        let root = -height / slope;
        let radial = (delta + unit * root).length();
        [((radial - radius).abs() <= epsilon).then_some(root), None]
    } else if height.abs() <= epsilon {
        let offset = -delta.dot(unit);
        radial_roots(radius, (delta + unit * offset).length(), offset, epsilon)
    } else {
        [None, None]
    };
    for distance in roots.into_iter().flatten() {
        if !(-epsilon..=length + epsilon).contains(&distance) {
            continue;
        }
        let fraction = (distance / length).clamp(0.0, 1.0);
        let position = start.lerp(end, fraction);
        if let Some(tb) = arc_parameter(arc, circle, position, epsilon) {
            let ta = line.domain_parameter(line.patch.line_fraction(fraction));
            let (a, b) = if flipped { (tb, ta) } else { (ta, tb) };
            out.push(CurveIntersection::Point { position, a, b });
        }
    }
}

fn intersect_circles(a: &Span, b: &Span, epsilon: f64, out: &mut Vec<CurveIntersection>) {
    let ca = a.circle.unwrap();
    let cb = b.circle.unwrap();
    let (ra, rb) = (ca.radius.abs(), cb.radius.abs());
    let (na, nb) = (ca.plane.normal(), cb.plane.normal());
    let axis = na.cross(nb);
    let delta = cb.plane.origin - ca.plane.origin;
    let (direction, base, roots) = if axis.length() * ra.max(rb) <= epsilon {
        let distance = delta.length();
        if distance <= epsilon || delta.dot(na).abs() > epsilon {
            return;
        }
        let unit = delta / distance;
        let along = (distance + (ra - rb) * (ra + rb) / distance) * 0.5;
        (
            na.cross(unit),
            ca.plane.origin + unit * along,
            radial_roots(ra, along.abs(), 0.0, epsilon),
        )
    } else {
        let direction = axis / axis.length();
        let offset_dir = na.cross(direction);
        let offset = delta.dot(nb) / offset_dir.dot(nb);
        (
            direction,
            ca.plane.origin + offset_dir * offset,
            radial_roots(ra, offset.abs(), 0.0, epsilon),
        )
    };
    for t in roots.into_iter().flatten() {
        let p = base + direction * t;
        if ((p - cb.plane.origin).length() - rb).abs() > epsilon {
            continue;
        }
        if let (Some(a), Some(b)) = (
            arc_parameter(a, ca, p, epsilon),
            arc_parameter(b, cb, p, epsilon),
        ) {
            out.push(CurveIntersection::Point { position: p, a, b });
        }
    }
}

/// Intersect the angular intervals of spans on the same geometric circle.
fn circular_overlap(a: &Span, b: &Span, epsilon: f64) -> Option<Option<CurveIntersection>> {
    let (ca, cb) = (a.circle?, b.circle?);
    let normal_dot = ca.plane.normal().dot(cb.plane.normal());
    if ca.plane.origin.distance(cb.plane.origin) > epsilon
        || (ca.radius.abs() - cb.radius.abs()).abs() > epsilon
        || ca.plane.normal().cross(cb.plane.normal()).length() * ca.radius.abs() > epsilon
    {
        return None;
    }
    let start = ca.angle(b.patch.ends()[0]);
    let signed_step = cb.sweep * normal_dot.signum();
    let shift = ((ca.start - start) / TAU).round() * TAU;
    let (a0, a1) = (ca.start, ca.start + ca.sweep);
    let (b0, b1) = (start + shift, start + shift + signed_step);
    let lo = a0.min(a1).max(b0.min(b1));
    let hi = a0.max(a1).min(b0.max(b1));
    let angular_epsilon = epsilon / ca.radius.abs();
    if lo > hi + angular_epsilon {
        return Some(None);
    }
    let ta = |angle: f64| (angle - a0) / ca.sweep;
    let tb = |angle: f64| (angle - b0) / signed_step;
    Some(Some(if hi - lo <= angular_epsilon {
        let theta = (hi + lo) * 0.5;
        CurveIntersection::Point {
            position: ca
                .plane
                .point_at(ca.radius * theta.cos(), ca.radius * theta.sin()),
            a: a.domain_parameter(ta(theta)),
            b: b.domain_parameter(tb(theta)),
        }
    } else {
        overlap(a, b, [ta(lo), ta(hi)], [tb(lo), tb(hi)])
    }))
}

fn same_poles(a: &[Pole], b: impl Iterator<Item = Pole>) -> bool {
    a.iter()
        .copied()
        .zip(b)
        .all(|((pa, wa), (pb, wb))| pa == pb && wa == wb)
}

fn span_intersections(
    a: &Span,
    b: &Span,
    tolerance: f64,
    epsilon: f64,
    remaining: &mut usize,
    events: &mut Vec<CurveIntersection>,
) -> Result<(), String> {
    if disjoint(a.patch.bounds, b.patch.bounds, epsilon) {
        return Ok(());
    }
    if a.patch.poles.len() == 2 && b.patch.poles.len() == 2 {
        events.extend(line_intersection(a, b, epsilon));
        return Ok(());
    }
    if let Some(event) = circular_overlap(a, b, epsilon) {
        events.extend(event);
        return Ok(());
    }
    match (a.circle, b.circle) {
        (Some(_), Some(_)) => {
            intersect_circles(a, b, epsilon, events);
            return Ok(());
        }
        (None, Some(_)) if a.patch.poles.len() == 2 => {
            line_arc(a, b, false, epsilon, events);
            return Ok(());
        }
        (Some(_), None) if b.patch.poles.len() == 2 => {
            line_arc(b, a, true, epsilon, events);
            return Ok(());
        }
        _ => {}
    }
    let poles = &b.patch.poles;
    if a.patch.poles.len() == poles.len() && a.circle.is_none() && b.circle.is_none() {
        for (reversed, range) in [(false, [0.0, 1.0]), (true, [1.0, 0.0])] {
            let same = if reversed {
                same_poles(&a.patch.poles, poles.iter().rev().copied())
            } else {
                same_poles(&a.patch.poles, poles.iter().copied())
            };
            if same {
                events.push(overlap(a, b, [0.0, 1.0], range));
                return Ok(());
            }
        }
    }

    let mut stack = vec![(a.patch.clone(), b.patch.clone())];
    while let Some((left, right)) = stack.pop() {
        if *remaining == 0 {
            return Err("Intersection is ambiguous or exceeds the subdivision budget.".into());
        }
        *remaining -= 1;
        if disjoint(left.bounds, right.bounds, epsilon)
            || separated_along_chord(&left, &right, epsilon)
            || separated_along_chord(&right, &left, epsilon)
        {
            continue;
        }
        let (lw, rw) = (left.width(), right.width());
        if lw.max(rw) <= tolerance * 0.25 {
            let middle = |range: [f64; 2]| (range[0] + range[1]) * 0.5;
            let (ta, tb, pa, pb) = (
                middle(left.range),
                middle(right.range),
                left.middle(),
                right.middle(),
            );
            if pa.distance(pb) <= tolerance {
                events.push(point(a, b, ta, tb, pa, pb));
                if events.len() > MAX_EVENTS {
                    return Err("Intersection results exceed the curve event budget.".into());
                }
            }
        } else if lw >= rw {
            let [lo, hi] = left.halves();
            stack.push((hi, right.clone()));
            stack.push((lo, right));
        } else {
            let [lo, hi] = right.halves();
            stack.push((left.clone(), hi));
            stack.push((left, lo));
        }
    }
    Ok(())
}

/// Intersect two curves in world coordinates. Point parameters follow each
/// curve's normalized domain. Interval events report coincident spans.
pub fn curve_intersections(
    a: &Curve,
    b: &Curve,
    tolerance: f64,
) -> Result<Vec<CurveIntersection>, String> {
    if !tolerance.is_finite() || tolerance <= 0.0 {
        return Err("Intersection tolerance must be finite and positive.".into());
    }
    let (left, right) = (prepared(a)?, prepared(b)?);
    let scale = left
        .iter()
        .chain(&right)
        .flat_map(|s| &s.patch.poles)
        .map(|(p, _)| p.x.abs().max(p.y.abs()).max(p.z.abs()))
        .fold(0.0_f64, f64::max);
    let epsilon = 64.0 * f64::EPSILON * scale;
    if tolerance <= epsilon * 8.0 {
        return Err(
            "Intersection tolerance is below floating-point precision for this model scale.".into(),
        );
    }
    let mut events = Vec::new();
    let mut remaining = MAX_PAIRS;
    for first in &left {
        for second in &right {
            if remaining == 0 || events.len() > MAX_EVENTS {
                return Err("Intersection exceeds the curve pair or event budget.".into());
            }
            remaining -= 1;
            span_intersections(
                first,
                second,
                tolerance,
                epsilon,
                &mut remaining,
                &mut events,
            )?;
        }
    }
    Ok(reduce_events(a, b, events, tolerance))
}

fn reduce_events(
    a: &Curve,
    b: &Curve,
    events: Vec<CurveIntersection>,
    tolerance: f64,
) -> Vec<CurveIntersection> {
    let mut ranges = Vec::new();
    let mut points = Vec::new();
    for event in events {
        match event {
            CurveIntersection::Point { position, a, b } => points.push((a, b, position)),
            CurveIntersection::Overlap { a, b } => ranges.push((a, b)),
        }
    }
    ranges.sort_by(|x, y| x.0[0].total_cmp(&y.0[0]).then(x.1[0].total_cmp(&y.1[0])));
    let mut merged: Vec<([f64; 2], [f64; 2])> = Vec::new();
    const PARAMETER_EPS: f64 = 1e-10;
    for (a, b) in ranges {
        if let Some((last_a, last_b)) = merged.last_mut() {
            if (last_a[1] - a[0]).abs() <= PARAMETER_EPS
                && (last_b[1] - b[0]).abs() <= PARAMETER_EPS
                && (last_b[1] - last_b[0]).signum() == (b[1] - b[0]).signum()
            {
                last_a[1] = a[1];
                last_b[1] = b[1];
                continue;
            }
        }
        merged.push((a, b));
    }
    let contains = |value: f64, range: [f64; 2]| {
        value >= range[0].min(range[1]) - PARAMETER_EPS
            && value <= range[0].max(range[1]) + PARAMETER_EPS
    };
    points.retain(|&(a, b, _)| {
        !merged
            .iter()
            .any(|&(ra, rb)| contains(a, ra) && contains(b, rb))
    });
    // A closed seam appears at two parameters. Both are valid for ordering
    // cuts, but should appear as one intersection with another curve.
    let (first_curve, second_curve) = (a, b);
    let seam_a = a.is_closed().then(|| a.point_at(0.0));
    let seam_b = b.is_closed().then(|| b.point_at(0.0));
    for (a, b, p) in &mut points {
        if *a > 0.5
            && seam_a.is_some_and(|s| {
                s.distance(*p) <= tolerance && same_branch(first_curve, *a, 1.0, s, tolerance)
            })
        {
            *a = 0.0;
        }
        if *b > 0.5
            && seam_b.is_some_and(|s| {
                s.distance(*p) <= tolerance && same_branch(second_curve, *b, 1.0, s, tolerance)
            })
        {
            *b = 0.0;
        }
    }
    points.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.total_cmp(&y.1)));
    let mut result = Vec::new();
    for (ta, tb, position) in points {
        if result.iter().any(|event| match *event {
            CurveIntersection::Point {
                position: previous,
                a: pa,
                b: pb,
            } => {
                previous.distance(position) <= tolerance
                    && same_branch(a, ta, pa, position, tolerance)
                    && same_branch(b, tb, pb, position, tolerance)
            }
            _ => false,
        }) {
            continue;
        }
        result.push(CurveIntersection::Point {
            position,
            a: ta,
            b: tb,
        });
    }
    result.extend(
        merged
            .into_iter()
            .map(|(a, b)| CurveIntersection::Overlap { a, b }),
    );
    result
}

pub(super) fn same_branch(curve: &Curve, a: f64, b: f64, point: Vec3, tolerance: f64) -> bool {
    (a - b).abs() <= 1e-10
        || [0.25, 0.5, 0.75]
            .into_iter()
            .all(|u| curve.point_at(a + (b - a) * u).distance(point) <= tolerance * 2.0)
}
