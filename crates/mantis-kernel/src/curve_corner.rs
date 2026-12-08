//! Exact line, arc, and chamfer geometry for a corner between two lines.

use crate::math::EPS;
use crate::polycurve::{PolyCurve, MAX_POLYCURVE_SEGMENTS};
use crate::{Curve, Plane, Vec3};

#[path = "curve_fillet.rs"]
mod fillet;
pub use fillet::fillet_curves;

#[derive(Clone, Copy, Debug)]
pub enum LineCorner {
    Fillet { radius: f64 },
    Chamfer { distances: [f64; 2] },
}

fn line_endpoints(curve: &Curve) -> Result<[Vec3; 2], String> {
    match *curve {
        Curve::Line { a, b } if a.is_finite() && b.is_finite() && a.distance(b) > EPS => Ok([a, b]),
        _ => Err("Select two nondegenerate line curves for the corner.".into()),
    }
}

fn fillet_distance(radius: f64, a: Vec3, b: Vec3) -> f64 {
    radius * (a + b).length() / (a - b).length()
}

fn fillet_arc(vertex: Vec3, a: Vec3, b: Vec3, radius: f64, distance: f64) -> Result<Curve, String> {
    let bisector = a + b;
    let sin_half = (a - b).length() * 0.5;
    let center = vertex + bisector.normalized() * (radius / sin_half);
    let x_axis = (vertex + a * distance - center).normalized();
    let y_axis = a.cross(b).normalized().cross(x_axis);
    let delta = vertex + b * distance - center;
    let angle = delta.dot(y_axis).atan2(delta.dot(x_axis));
    let arc = Curve::Arc {
        plane: Plane {
            origin: center,
            x_axis,
            y_axis,
        },
        radius,
        start_angle: 0.0,
        end_angle: angle,
    };
    if !arc.point_at(0.0).is_finite() || !arc.point_at(1.0).is_finite() || angle.abs() <= EPS {
        return Err("Fillet radius is outside the numeric range for this corner.".into());
    }
    Ok(arc)
}

/// Round or bevel a corner between two lines. The nearest end of each line
/// is replaced by the join. The distant ends keep their original positions.
/// Intersections outside the original domains extend the affected lines.
pub fn line_corner(
    first: &Curve,
    second: &Curve,
    corner: LineCorner,
    tolerance: f64,
) -> Result<Curve, String> {
    if !tolerance.is_finite() || tolerance <= 0.0 {
        return Err("Corner tolerance must be finite and positive.".into());
    }
    let [a0, a1] = line_endpoints(first)?;
    let [b0, b1] = line_endpoints(second)?;
    let a_direction = (a1 - a0).normalized();
    let b_direction = (b1 - b0).normalized();
    let normal = a_direction.cross(b_direction);
    let denominator = normal.length_sq();
    if !denominator.is_finite() || denominator <= 1e-20 {
        return Err("Corner lines must meet at a nonzero angle.".into());
    }
    let gap = b0 - a0;
    let da = gap.cross(b_direction).dot(normal) / denominator;
    let db = gap.cross(a_direction).dot(normal) / denominator;
    let pa = a0 + a_direction * da;
    let pb = b0 + b_direction * db;
    if !pa.is_finite() || !pb.is_finite() || pa.distance(pb) > tolerance {
        return Err("Corner lines must lie in a common plane within tolerance.".into());
    }
    let vertex = pa.lerp(pb, 0.5);
    let a_far = if pa.distance(a0) > pa.distance(a1) {
        a0
    } else {
        a1
    };
    let b_far = if pb.distance(b0) > pb.distance(b1) {
        b0
    } else {
        b1
    };
    let a_extent = a_far.distance(pa);
    let b_extent = b_far.distance(pb);
    let a_ray = (a_far - pa).normalized();
    let b_ray = (b_far - pb).normalized();
    let [a_distance, b_distance] = match corner {
        LineCorner::Fillet { radius } => {
            if !radius.is_finite() || radius < 0.0 {
                return Err("Fillet radius must be finite and nonnegative.".into());
            }
            [fillet_distance(radius, a_ray, b_ray); 2]
        }
        LineCorner::Chamfer { distances } => distances,
    };
    if [a_distance, b_distance]
        .into_iter()
        .any(|d| !d.is_finite() || d < 0.0)
    {
        return Err("Corner trim distances must be finite and nonnegative.".into());
    }
    if a_distance >= a_extent - EPS || b_distance >= b_extent - EPS {
        return Err("The corner size leaves too little of a selected line.".into());
    }
    let mut start = vertex + a_ray * a_distance;
    let mut end = vertex + b_ray * b_distance;
    let connection = match corner {
        LineCorner::Fillet { radius } if radius > 0.0 => {
            let arc = fillet_arc(vertex, a_ray, b_ray, radius, a_distance)?;
            start = arc.point_at(0.0);
            end = arc.point_at(1.0);
            Some(arc)
        }
        LineCorner::Chamfer { .. } if start.distance(end) > EPS => {
            Some(Curve::Line { a: start, b: end })
        }
        _ => {
            end = start;
            None
        }
    };
    let mut segments = vec![Curve::Line { a: a_far, b: start }];
    segments.extend(connection);
    segments.push(Curve::Line { a: end, b: b_far });
    Ok(Curve::PolyCurve(PolyCurve::new(segments, false)?))
}

/// Round the corners of a polyline or a composite curve made of straight
/// segments. Adjacent fillets must leave a positive length of each edge.
pub fn fillet_corners(curve: &Curve, radius: f64) -> Result<Curve, String> {
    if !radius.is_finite() || radius <= EPS {
        return Err("FilletCorners radius must be finite and positive.".into());
    }
    let closed = curve.is_closed();
    let mut points = match curve {
        Curve::Polyline { points, .. } => points.clone(),
        Curve::PolyCurve(poly) => {
            let mut points = vec![line_endpoints(&poly.segments()[0])?[0]];
            for segment in poly.segments() {
                points.push(line_endpoints(segment)?[1]);
            }
            if closed {
                points.pop();
            }
            points
        }
        _ => return Err("Select a polyline or joined straight segments for FilletCorners.".into()),
    };
    if closed && points.len() > 1 && points[0].distance(*points.last().unwrap()) <= EPS {
        points.pop();
    }
    let count = points.len();
    if !(3..=MAX_POLYCURVE_SEGMENTS + 1).contains(&count) || points.iter().any(|p| !p.is_finite()) {
        return Err(
            "FilletCorners requires at least three valid vertices within the segment limit.".into(),
        );
    }
    let edges = count - usize::from(!closed);
    let lengths: Vec<_> = (0..edges)
        .map(|i| points[i].distance(points[(i + 1) % count]))
        .collect();
    if lengths
        .iter()
        .any(|length| !length.is_finite() || *length <= EPS)
    {
        return Err("FilletCorners needs distinct adjacent vertices.".into());
    }
    let mut arcs = vec![None; count];
    let mut distances = vec![0.0; count];
    for i in usize::from(!closed)..count - usize::from(!closed) {
        let before = (i + count - 1) % count;
        let after = (i + 1) % count;
        let a = (points[before] - points[i]) / lengths[before];
        let b = (points[after] - points[i]) / lengths[i];
        if a.cross(b).length_sq() <= 1e-20 {
            if a.dot(b) < 0.0 {
                continue;
            }
            return Err("FilletCorners cannot round a reversal in the curve.".into());
        }
        let distance = fillet_distance(radius, a, b);
        if !distance.is_finite() || distance >= lengths[before].min(lengths[i]) - EPS {
            return Err("A fillet at this radius consumes an adjacent edge.".into());
        }
        distances[i] = distance;
        arcs[i] = Some(fillet_arc(points[i], a, b, radius, distance)?);
    }
    let arc_count = arcs.iter().flatten().count();
    if arc_count == 0 || arc_count + edges > MAX_POLYCURVE_SEGMENTS {
        return Err("FilletCorners needs roundable vertices within the segment limit.".into());
    }
    let mut segments = Vec::with_capacity(edges + arc_count);
    for (i, length) in lengths.into_iter().enumerate() {
        let next = (i + 1) % count;
        if distances[i] + distances[next] >= length - EPS {
            return Err("The adjacent corner fillets overlap on an edge.".into());
        }
        let a = arcs[i].as_ref().map_or(points[i], |arc| arc.point_at(1.0));
        let b = arcs[next]
            .as_ref()
            .map_or(points[next], |arc| arc.point_at(0.0));
        segments.push(Curve::Line { a, b });
        segments.extend(arcs[next].iter().cloned());
    }
    Ok(Curve::PolyCurve(PolyCurve::new(segments, closed)?))
}
