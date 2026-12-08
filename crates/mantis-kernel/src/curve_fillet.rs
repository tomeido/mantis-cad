//! Exact fillets between coplanar lines and circular arcs.

use super::{line_corner, LineCorner};
use crate::curve::{curve_intersections, CurveIntersection};
use crate::math::EPS;
use crate::polycurve::PolyCurve;
use crate::{Curve, Plane, Vec3};
use std::f64::consts::{PI, TAU};

fn validate(curve: &Curve, plane: &Plane, tolerance: f64) -> Result<(), String> {
    let valid = match curve {
        Curve::Line { a, b } => a.distance(*b) > EPS,
        Curve::Arc {
            plane: other,
            radius,
            start_angle,
            end_angle,
        } => {
            let normal = other.normal();
            radius.is_finite()
                && *radius > EPS
                && ((end_angle - start_angle).abs() * radius) > EPS
                && (end_angle - start_angle).abs() < TAU - EPS
                && normal != Vec3::ZERO
                && normal.cross(plane.normal()).length() <= 1e-9
        }
        _ => false,
    };
    if !valid {
        return Err("Fillet needs nondegenerate lines or open circular arcs in one plane.".into());
    }
    let normal = plane.normal();
    if normal == Vec3::ZERO
        || [0.0, 0.5, 1.0].into_iter().any(|t| {
            let point = curve.point_at(t);
            !point.is_finite() || (point - plane.origin).dot(normal).abs() > tolerance
        })
    {
        return Err("Fillet curves must lie in a common plane within tolerance.".into());
    }
    Ok(())
}

fn offset_paths(curve: &Curve, plane: &Plane, radius: f64, span: f64) -> Vec<Curve> {
    match curve {
        Curve::Arc {
            plane: arc,
            radius: original,
            ..
        } => [original + radius, (original - radius).abs()]
            .into_iter()
            .filter(|offset| *offset > EPS)
            .map(|radius| Curve::Circle {
                plane: *arc,
                radius,
            })
            .collect(),
        Curve::Line { a, b } => {
            let direction = (*b - *a).normalized();
            let closest = *a + direction * (plane.origin - *a).dot(direction);
            let side = plane.normal().cross(direction).normalized() * radius;
            [-1., 1.]
                .into_iter()
                .map(|sign| {
                    let location = closest + side * sign;
                    Curve::Line {
                        a: location - direction * span,
                        b: location + direction * span,
                    }
                })
                .collect()
        }
        _ => Vec::new(),
    }
}

fn trimmed_to_fillet(source: &Curve, center: Vec3, radius: f64, trim_start: bool) -> Option<Curve> {
    match source {
        Curve::Line { a, b } => {
            let (near, far) = if trim_start { (*a, *b) } else { (*b, *a) };
            let direction = (near - far).normalized();
            let length = (center - far).dot(direction);
            (length > EPS).then_some(Curve::Line {
                a: far,
                b: far + direction * length,
            })
        }
        Curve::Arc {
            plane,
            radius: original,
            start_angle,
            end_angle,
        } => {
            let direction = (center - plane.origin).normalized();
            if direction == Vec3::ZERO {
                return None;
            }
            let radial = direction * *original;
            let positive = (plane.origin + radial).distance(center);
            let negative = (plane.origin - radial).distance(center);
            let radial = if (positive - radius).abs() <= (negative - radius).abs() {
                radial
            } else {
                -radial
            };
            let angle = radial.dot(plane.y_axis).atan2(radial.dot(plane.x_axis));
            let (near, far) = if trim_start {
                (*start_angle, *end_angle)
            } else {
                (*end_angle, *start_angle)
            };
            let unwrapped = near + (angle - near + PI).rem_euclid(TAU) - PI;
            let sweep = unwrapped - far;
            if sweep.signum() != (near - far).signum()
                || sweep.abs() * original <= EPS
                || sweep.abs() >= TAU - EPS
            {
                return None;
            }
            Some(Curve::Arc {
                plane: *plane,
                radius: *original,
                start_angle: far,
                end_angle: unwrapped,
            })
        }
        _ => None,
    }
}

fn joined_fillet(
    first: &Curve,
    second: &Curve,
    center: Vec3,
    normal: Vec3,
    radius: f64,
    trim: [bool; 2],
) -> Option<(f64, Curve)> {
    let left = trimmed_to_fillet(first, center, radius, trim[0])?;
    let right = trimmed_to_fillet(second, center, radius, trim[1])?
        .reversed()
        .ok()?;
    let start = left.point_at(1.0);
    let end = right.point_at(0.0);
    let x = (start - center).normalized();
    let y = normal.cross(x).normalized();
    let start_tangent = left.tangent_at(1.0);
    let delta = end - center;
    let angle = delta.dot(y).atan2(delta.dot(x));
    let positive = start_tangent.dot(y) > 0.0;
    let sweep = if positive {
        angle.rem_euclid(TAU)
    } else {
        -(-angle).rem_euclid(TAU)
    };
    if sweep.abs() <= EPS || sweep.abs() >= TAU - EPS {
        return None;
    }
    let arc = Curve::Arc {
        plane: Plane {
            origin: center,
            x_axis: x,
            y_axis: y,
        },
        radius,
        start_angle: 0.0,
        end_angle: sweep,
    };
    if arc.tangent_at(0.0).dot(start_tangent) < 1.0 - 1e-8
        || arc.tangent_at(1.0).dot(right.tangent_at(0.0)) < 1.0 - 1e-8
    {
        return None;
    }
    let score = start.distance(first.point_at(f64::from(u8::from(!trim[0]))))
        + end.distance(second.point_at(f64::from(u8::from(!trim[1]))));
    let result = PolyCurve::new(vec![left, arc, right], false).ok()?;
    Some((score, Curve::PolyCurve(result)))
}

/// Join two coplanar lines or circular arcs with an exact tangent fillet.
/// For an arc corner, the closest pair of original ends is used as the join.
pub fn fillet_curves(
    first: &Curve,
    second: &Curve,
    radius: f64,
    tolerance: f64,
) -> Result<Curve, String> {
    let (plane, largest_radius) = match (first, second) {
        (Curve::Line { .. }, Curve::Line { .. }) => {
            return line_corner(first, second, LineCorner::Fillet { radius }, tolerance);
        }
        (
            Curve::Arc {
                plane, radius: a, ..
            },
            Curve::Arc { radius: b, .. },
        ) => (*plane, a.max(*b)),
        (Curve::Arc { plane, radius, .. }, _) | (_, Curve::Arc { plane, radius, .. }) => {
            (*plane, *radius)
        }
        _ => return Err("Fillet needs lines or open circular arcs.".into()),
    };
    if !radius.is_finite() || radius <= EPS || !tolerance.is_finite() || tolerance <= 0.0 {
        return Err("Arc fillets need a positive finite radius and tolerance.".into());
    }
    validate(first, &plane, tolerance)?;
    validate(second, &plane, tolerance)?;
    let normal = plane.normal();
    // For a line–arc pair, the line is bounded around the arc center so every
    // intersection of their offset loci remains inside the search domain.
    let span = (largest_radius + radius + tolerance) * 2.0;
    let first_paths = offset_paths(first, &plane, radius, span);
    let second_paths = offset_paths(second, &plane, radius, span);
    let trim = [[true, true], [true, false], [false, true], [false, false]]
        .into_iter()
        .min_by(|a, b| {
            let separation = |end: &[bool; 2]| {
                first
                    .point_at(f64::from(u8::from(!end[0])))
                    .distance(second.point_at(f64::from(u8::from(!end[1]))))
            };
            separation(a).total_cmp(&separation(b))
        })
        .unwrap_or([true, true]);
    let mut best = None;
    for a in &first_paths {
        for b in &second_paths {
            for hit in curve_intersections(a, b, tolerance)? {
                if let CurveIntersection::Point { position, .. } = hit {
                    if let Some(candidate) =
                        joined_fillet(first, second, position, normal, radius, trim)
                    {
                        if best
                            .as_ref()
                            .is_none_or(|current: &(f64, Curve)| candidate.0 < current.0)
                        {
                            best = Some(candidate);
                        }
                    }
                }
            }
        }
    }
    best.map(|(_, curve)| curve)
        .ok_or_else(|| "No tangent fillet fits the nearest curve ends for this radius.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arc(x: f64, y: f64, start_angle: f64, end_angle: f64) -> Curve {
        Curve::Arc {
            plane: Plane::world_xy_at(Vec3::new(x, y, 0.0)),
            radius: 2.0,
            start_angle,
            end_angle,
        }
    }

    fn assert_join(first: &Curve, second: &Curve) {
        let result = fillet_curves(first, second, 1.0, 1e-6).unwrap();
        let Curve::PolyCurve(curve) = result else {
            panic!("expected a joined fillet")
        };
        let [left, fillet, right] = curve.segments() else {
            panic!("expected three fillet segments")
        };
        assert!(left.point_at(0.0).distance(first.point_at(0.0)) < 1e-10);
        assert!(right.point_at(1.0).distance(second.point_at(1.0)) < 1e-10);
        assert!(matches!(fillet, Curve::Arc { radius, .. } if *radius == 1.0));
        assert!(left.tangent_at(1.0).dot(fillet.tangent_at(0.0)) > 1.0 - 1e-10);
        assert!(fillet.tangent_at(1.0).dot(right.tangent_at(0.0)) > 1.0 - 1e-10);
    }

    #[test]
    fn line_and_arc_join_with_true_tangency() {
        let line = Curve::Line {
            a: Vec3::new(-4.0, 0.0, 0.0),
            b: Vec3::ZERO,
        };
        let arc = arc(2.0, 0.0, PI, PI / 2.0);
        assert_join(&line, &arc);
        assert_join(&arc.reversed().unwrap(), &line.reversed().unwrap());
    }

    #[test]
    fn two_circular_arcs_join_with_true_tangency() {
        let first = arc(0.0, -2.0, PI, PI / 2.0);
        let second = arc(2.0, 0.0, PI, PI / 2.0);
        assert_join(&first, &second);
    }

    #[test]
    fn arc_fillet_rejects_non_coplanar_line() {
        let line = Curve::Line {
            a: Vec3::new(-4.0, 0.0, 2.0),
            b: Vec3::Z * 2.0,
        };
        assert!(fillet_curves(&line, &arc(2.0, 0.0, PI, PI / 2.0), 1.0, 1e-6).is_err());
    }
}
