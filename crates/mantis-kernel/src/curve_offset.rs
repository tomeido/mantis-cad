//! Offset planar curves with analytic line/arc pieces and adaptive NURBS sampling.

use crate::curve::{curve_intersections, CurveIntersection};
use crate::curve_quality::Prepared;
use crate::polycurve::{PolyCurve, MAX_POLYCURVE_SEGMENTS};
use crate::{Curve, Plane, Vec3};
use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OffsetCorner {
    Sharp,
    Round,
    Chamfer,
    Smooth,
    Open,
}

const SAMPLE_LIMIT: usize = 4096;

struct Piece {
    source: Curve,
    shifted: Curve,
    range: [f64; 2],
}

impl Piece {
    fn materialize(&self) -> Result<Curve, String> {
        self.shifted
            .subcurve(self.range[0], self.range[1])
            .map_err(|_| "Offset folds across a neighboring corner. Reduce the distance.".into())
    }
}

/// Offset a curve to its left for a positive distance, looking along its
/// oriented plane normal. A supplied normal controls which side is left.
/// Lines and circular arcs stay analytic. Smooth offsets are sampled
/// adaptively and returned as polylines.
pub fn offset_curve(
    source: &Curve,
    distance: f64,
    normal: Option<Vec3>,
    corner: OffsetCorner,
    tolerance: f64,
) -> Result<Vec<Curve>, String> {
    if !distance.is_finite() || distance == 0.0 || !tolerance.is_finite() || tolerance <= 0.0 {
        return Err("Offset requires a finite nonzero distance and a positive tolerance.".into());
    }
    let mut points = Vec::new();
    collect_points(source, &mut points)?;
    let origin = points[0];
    let strongest = points
        .iter()
        .map(|&p| p - origin)
        .max_by(|a, b| a.length_sq().total_cmp(&b.length_sq()))
        .unwrap();
    let normal = match normal {
        Some(n) => {
            if !n.is_finite() || n.normalized() == Vec3::ZERO {
                return Err("Offset plane normal must be finite and nonzero.".into());
            }
            n.normalized()
        }
        None => match source {
            Curve::Arc { plane, .. } | Curve::Circle { plane, .. } => plane.normal(),
            _ => inferred_normal(origin, strongest, &points, tolerance),
        },
    };
    if normal == Vec3::ZERO
        || points
            .iter()
            .any(|&p| (p - origin).dot(normal).abs() > tolerance)
    {
        return Err("Offset needs a curve in a single plane parallel to the offset plane.".into());
    }

    let mut parts = Vec::new();
    let mut samples = 0;
    add_pieces(
        source,
        normal,
        distance,
        tolerance,
        &mut parts,
        &mut samples,
    )?;
    if parts.is_empty() {
        return Err("Offset source has no usable segment.".into());
    }
    if parts.len() == 1 {
        return Ok(vec![parts.pop().unwrap().shifted]);
    }

    let closed = source.is_closed();
    let mut joins = Vec::new();
    for i in 0..parts.len() - usize::from(!closed) {
        let next = (i + 1) % parts.len();
        let (left, right) = two_parts(&mut parts, i, next);
        joins.push(join_corner(
            left, right, normal, distance, corner, tolerance,
        )?);
    }

    // If a closed chain has open corners, start immediately after one gap
    // so the first and last result cannot be parts of the same open chain.
    let first_gap = joins.iter().position(Option::is_none);
    let start = if closed {
        first_gap.map_or(0, |i| (i + 1) % parts.len())
    } else {
        0
    };
    let mut outputs = Vec::new();
    let mut chain = Vec::new();
    for k in 0..parts.len() {
        let i = (start + k) % parts.len();
        push_piece(&mut chain, parts[i].materialize()?, tolerance)?;
        if let Some(Some(segments)) = joins.get(i) {
            for segment in segments {
                push_piece(&mut chain, segment.clone(), tolerance)?;
            }
        } else {
            outputs.push(finish_chain(std::mem::take(&mut chain), false, tolerance)?);
        }
    }
    if !chain.is_empty() {
        outputs.push(finish_chain(
            chain,
            closed && first_gap.is_none(),
            tolerance,
        )?);
    }
    Ok(outputs)
}

fn collect_points(curve: &Curve, points: &mut Vec<Vec3>) -> Result<(), String> {
    match curve {
        Curve::Line { a, b } => points.extend([*a, *b]),
        Curve::Polyline {
            points: vertices, ..
        } => points.extend_from_slice(vertices),
        Curve::Nurbs(n) => points.extend_from_slice(&n.control_points),
        Curve::Circle { plane, radius } | Curve::Arc { plane, radius, .. } => {
            points.extend([
                plane.origin,
                plane.origin + plane.x_axis * *radius,
                plane.origin + plane.y_axis * *radius,
            ]);
        }
        Curve::PolyCurve(poly) => {
            for part in poly.segments() {
                collect_points(part, points)?;
            }
        }
    }
    if points.is_empty() || points.len() > 32_768 || points.iter().any(|p| !p.is_finite()) {
        return Err(
            "Offset source needs finite geometry with at most 32768 defining points.".into(),
        );
    }
    Ok(())
}

fn inferred_normal(origin: Vec3, strongest: Vec3, points: &[Vec3], tolerance: f64) -> Vec3 {
    let axis = strongest.normalized();
    let area = points
        .iter()
        .map(|&p| axis.cross(p - origin))
        .max_by(|a, b| a.length_sq().total_cmp(&b.length_sq()))
        .unwrap();
    if area.length() <= tolerance {
        let z = (Vec3::Z - axis * axis.z).normalized();
        return if z == Vec3::ZERO { Vec3::X } else { z };
    }
    let n = area.normalized();
    for component in [n.z, n.y, n.x] {
        if component.abs() > 1e-12 {
            return n * component.signum();
        }
    }
    Vec3::ZERO
}

fn two_parts(parts: &mut [Piece], first: usize, second: usize) -> (&mut Piece, &mut Piece) {
    if first < second {
        let (left, right) = parts.split_at_mut(second);
        (&mut left[first], &mut right[0])
    } else {
        let (left, right) = parts.split_at_mut(first);
        (&mut right[0], &mut left[second])
    }
}

fn add_pieces(
    curve: &Curve,
    normal: Vec3,
    distance: f64,
    tolerance: f64,
    pieces: &mut Vec<Piece>,
    samples: &mut usize,
) -> Result<(), String> {
    let shifted = match curve {
        Curve::Line { a, b } => {
            let tangent = (*b - *a).normalized();
            if tangent == Vec3::ZERO {
                return Ok(());
            }
            let shift = normal.cross(tangent).normalized() * distance;
            Curve::Line {
                a: *a + shift,
                b: *b + shift,
            }
        }
        Curve::Circle { plane, radius } => Curve::Circle {
            plane: *plane,
            radius: offset_radius(*plane, *radius, 1.0, normal, distance, tolerance)?,
        },
        Curve::Arc {
            plane,
            radius,
            start_angle,
            end_angle,
        } => Curve::Arc {
            plane: *plane,
            radius: offset_radius(
                *plane,
                *radius,
                end_angle - start_angle,
                normal,
                distance,
                tolerance,
            )?,
            start_angle: *start_angle,
            end_angle: *end_angle,
        },
        Curve::Polyline { .. } => {
            for part in curve.exploded() {
                if let Curve::Line { .. } = part {
                    add_pieces(&part, normal, distance, tolerance, pieces, samples)?;
                }
            }
            return Ok(());
        }
        Curve::PolyCurve(poly) => {
            for part in poly.segments() {
                add_pieces(part, normal, distance, tolerance, pieces, samples)?;
            }
            return Ok(());
        }
        Curve::Nurbs(n) => {
            // Validate the spline before reading the active knot interval.
            let _ = Prepared::new(curve)?;
            let degree = n.degree;
            let start = n.knots[degree];
            let length = n.knots[n.control_points.len()] - start;
            let mut breaks = vec![0.0];
            let active = &n.knots[degree + 1..n.control_points.len()];
            for run in active.chunk_by(|a, b| a == b) {
                let t = (run[0] - start) / length;
                if t > 0.0 && t < 1.0 && run.len() >= degree {
                    breaks.push(t);
                }
            }
            breaks.push(1.0);
            if breaks.len() > 2 {
                for span in breaks.windows(2) {
                    let part = curve.subcurve(span[0], span[1])?;
                    append_shifted(
                        &part,
                        sampled_offset(&part, normal, distance, tolerance, samples)?,
                        pieces,
                    )?;
                }
                return Ok(());
            }
            sampled_offset(curve, normal, distance, tolerance, samples)?
        }
    };
    append_shifted(curve, shifted, pieces)
}

fn append_shifted(source: &Curve, shifted: Curve, pieces: &mut Vec<Piece>) -> Result<(), String> {
    if pieces.len() == MAX_POLYCURVE_SEGMENTS {
        return Err("Offset exceeds the segment limit.".into());
    }
    if !shifted.point_at(0.0).is_finite() || !shifted.point_at(1.0).is_finite() {
        return Err("Offset is outside the numeric range.".into());
    }
    pieces.push(Piece {
        source: source.clone(),
        shifted,
        range: [0.0, 1.0],
    });
    Ok(())
}

fn offset_radius(
    plane: Plane,
    radius: f64,
    sweep: f64,
    normal: Vec3,
    distance: f64,
    tolerance: f64,
) -> Result<f64, String> {
    let orientation = plane.normal().dot(normal);
    if orientation.abs() < 1.0 - 1e-9 || !radius.is_finite() || !sweep.is_finite() || sweep == 0.0 {
        return Err("Offset requires a valid circular curve in the specified plane.".into());
    }
    let shifted = radius - distance * orientation.signum() * radius.signum() * sweep.signum();
    if !shifted.is_finite() || radius.signum() * shifted <= 0.0 || shifted.abs() < tolerance * 1e-6
    {
        return Err("Offset collapses or reverses the radius. Reduce the distance.".into());
    }
    Ok(shifted)
}

fn sampled_offset(
    curve: &Curve,
    normal: Vec3,
    distance: f64,
    tolerance: f64,
    samples: &mut usize,
) -> Result<Curve, String> {
    let source = Prepared::new(curve)?;
    let at = |t: f64| {
        let (point, tangent) = source.position_and_tangent(t);
        let left = normal.cross(tangent).normalized();
        let shifted = point + left * distance;
        if left == Vec3::ZERO || !shifted.is_finite() {
            return Err(
                "Offset has an undefined tangent or exceeds the numeric range.".to_string(),
            );
        }
        Ok(shifted)
    };

    let Curve::Nurbs(n) = curve else {
        unreachable!()
    };
    let mut knots = vec![0.0];
    let low = n.knots[n.degree];
    let extent = n.knots[n.control_points.len()] - low;
    knots.extend(
        n.knots[n.degree + 1..n.control_points.len()]
            .iter()
            .map(|&k| (k - low) / extent)
            .filter(|&t| t > 0.0 && t < 1.0),
    );
    knots.push(1.0);
    knots.dedup();
    let mut queue = VecDeque::new();
    for window in knots.windows(2) {
        queue.push_back((window[0], window[1], at(window[0])?, at(window[1])?, 0));
    }
    let mut result = vec![at(0.0)?];
    while let Some((a, b, p, q, depth)) = queue.pop_front() {
        let m = (a + b) * 0.5;
        let midpoint = at(m)?;
        let direction = q - p;
        let distance_to_chord = |point: Vec3| {
            let t = if direction.length_sq() > 0.0 {
                ((point - p).dot(direction) / direction.length_sq()).clamp(0.0, 1.0)
            } else {
                0.0
            };
            point.distance(p.lerp(q, t))
        };
        let error = distance_to_chord(midpoint)
            .max(distance_to_chord(at((a + m) * 0.5)?))
            .max(distance_to_chord(at((m + b) * 0.5)?));
        if error <= tolerance * 0.5 && depth >= 2 {
            result.push(q);
            *samples += 1;
            if *samples > SAMPLE_LIMIT {
                return Err("Offset sampling limit reached. Increase the tolerance.".into());
            }
        } else {
            if depth >= 22 || queue.len() + *samples > SAMPLE_LIMIT {
                return Err("Offset sampling limit reached. Increase the tolerance.".into());
            }
            queue.push_front((m, b, midpoint, q, depth + 1));
            queue.push_front((a, m, p, midpoint, depth + 1));
        }
    }
    let closed = curve.is_closed();
    if closed && result[0].distance(*result.last().unwrap()) > tolerance {
        return Err("Offset endpoints differ at the closed spline seam.".into());
    }
    Ok(Curve::Polyline {
        points: result,
        closed,
    })
}

fn join_corner(
    left: &mut Piece,
    right: &mut Piece,
    normal: Vec3,
    distance: f64,
    style: OffsetCorner,
    tolerance: f64,
) -> Result<Option<Vec<Curve>>, String> {
    let center = left.source.point_at(1.0);
    let a = left.shifted.point_at(1.0);
    let b = right.shifted.point_at(0.0);
    if a.distance(b) <= tolerance {
        return Ok(Some(Vec::new()));
    }
    let u = left.source.tangent_at(1.0);
    let v = right.source.tangent_at(0.0);
    let turn = u.cross(v).dot(normal);
    if turn.abs() <= 1e-10 && u.dot(v) < 0.0 {
        return Err("Offset encountered a 180-degree turn.".into());
    }
    if turn * distance > 0.0 {
        let pair = curve_intersections(&left.shifted, &right.shifted, tolerance)?
            .into_iter()
            .map(|event| match event {
                CurveIntersection::Point { a, b, .. } => (a, b),
                CurveIntersection::Overlap { a, b } => ((a[0] + a[1]) * 0.5, (b[0] + b[1]) * 0.5),
            })
            .min_by(|p, q| (1.0 - p.0 + p.1).total_cmp(&(1.0 - q.0 + q.1)));
        let Some((end, start)) = pair else {
            return Err("An inward offset corner collapsed. Reduce the distance.".into());
        };
        left.range[1] = end;
        right.range[0] = start;
        return Ok(Some(Vec::new()));
    }
    Ok(Some(match style {
        OffsetCorner::Open => return Ok(None),
        OffsetCorner::Chamfer => vec![Curve::Line { a, b }],
        OffsetCorner::Smooth => vec![left.shifted.tangent_blend_to(&right.shifted, 1.0)?],
        OffsetCorner::Round => {
            let x = (a - center).normalized();
            let y = normal.cross(x).normalized();
            let delta = b - center;
            let sweep = delta.dot(y).atan2(delta.dot(x));
            vec![Curve::Arc {
                plane: Plane {
                    origin: center,
                    x_axis: x,
                    y_axis: y,
                },
                radius: distance.abs(),
                start_angle: 0.0,
                end_angle: sweep,
            }]
        }
        OffsetCorner::Sharp => {
            if turn.abs() <= 1e-10 {
                return Ok(Some(vec![Curve::Line { a, b }]));
            }
            let extension = (b - a).cross(v).dot(normal) / turn;
            if extension.abs() > distance.abs() * 1000.0 {
                return Err("Sharp offset corner exceeds the extension limit. Choose a rounded or beveled corner.".into());
            }
            let m = a + u * extension;
            vec![Curve::Line { a, b: m }, Curve::Line { a: m, b }]
        }
    }))
}

fn push_piece(chain: &mut Vec<Curve>, next: Curve, tolerance: f64) -> Result<(), String> {
    let end = next.point_at(1.0);
    let start = next.point_at(0.0);
    if let Curve::Line { .. } = next {
        if start == end {
            return Ok(());
        }
        if let Some(Curve::Line { a, b }) = chain.last_mut() {
            let u = (*b - *a).normalized();
            let v = (end - start).normalized();
            if b.distance(start) <= tolerance && u.dot(v) >= 0.0 && u.cross(v).length() < 1e-10 {
                *b = end;
                return Ok(());
            }
        }
    }
    if let Some(last) = chain.last() {
        let a = last.point_at(1.0);
        let gap = a.distance(start);
        if gap > tolerance {
            return Err("Offset corner pieces cannot be connected within the tolerance.".into());
        }
        let scale = a.length().max(start.length()).max(1.0);
        if gap > 16.0 * f64::EPSILON * scale {
            chain.push(Curve::Line { a, b: start });
        }
    }
    chain.push(next);
    Ok(())
}

fn finish_chain(mut chain: Vec<Curve>, closed: bool, tolerance: f64) -> Result<Curve, String> {
    if chain.len() == 1 {
        return Ok(chain.pop().unwrap());
    }
    let Some(first) = chain.first() else {
        return Err("Offset produced an empty chain.".into());
    };
    if closed {
        let start = first.point_at(0.0);
        let end = chain.last().unwrap().point_at(1.0);
        let gap = start.distance(end);
        if gap > tolerance {
            return Err("Offset could not close the seam within the tolerance.".into());
        }
        if gap > 16.0 * f64::EPSILON * start.length().max(end.length()).max(1.0) {
            chain.push(Curve::Line { a: end, b: start });
        }
    }
    if chain.iter().all(|p| matches!(p, Curve::Line { .. })) {
        let mut points: Vec<_> = chain.iter().map(|p| p.point_at(0.0)).collect();
        if !closed {
            points.push(chain.last().unwrap().point_at(1.0));
        }
        return Ok(Curve::Polyline { points, closed });
    }
    Ok(Curve::PolyCurve(PolyCurve::new(chain, closed)?))
}
