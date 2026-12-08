//! Exact line, arc, and chamfer geometry for a corner between two lines.

use crate::math::EPS;
use crate::polycurve::PolyCurve;
use crate::{Curve, Plane, Vec3};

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
    let bisector = a_ray + b_ray;
    let sin_half = (a_ray - b_ray).length() * 0.5;
    let cos_half = bisector.length() * 0.5;
    let [a_distance, b_distance] = match corner {
        LineCorner::Fillet { radius } => {
            if !radius.is_finite() || radius < 0.0 {
                return Err("Fillet radius must be finite and nonnegative.".into());
            }
            [radius * cos_half / sin_half; 2]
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
            let center = vertex + bisector.normalized() * (radius / sin_half);
            let x_axis = (start - center).normalized();
            let y_axis = a_ray.cross(b_ray).normalized().cross(x_axis);
            let delta = end - center;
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
            start = arc.point_at(0.0);
            end = arc.point_at(1.0);
            if !start.is_finite() || !end.is_finite() || angle.abs() <= EPS {
                return Err("Fillet radius is outside the numeric range for this corner.".into());
            }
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
