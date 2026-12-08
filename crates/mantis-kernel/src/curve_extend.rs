//! Extensions measured along the endpoint continuation in model units.

use crate::curve_quality::Prepared;
use crate::math::EPS;
use crate::polycurve::PolyCurve;
use crate::{Curve, Vec3};
use std::f64::consts::TAU;

#[derive(Clone, Copy, Debug)]
pub enum ExtendEnd {
    Start,
    End,
    Both,
}

fn line_endpoint(point: Vec3, direction: Vec3, length: f64) -> Result<Vec3, String> {
    let direction = direction.normalized();
    let extended = point + direction * length;
    if !extended.is_finite() || extended == point || direction == Vec3::ZERO {
        return Err("Cannot extend the curve at this endpoint and length.".into());
    }
    Ok(extended)
}

fn extend_one(curve: &Curve, length: f64, start: bool) -> Result<Curve, String> {
    let extended = match curve {
        &Curve::Line { mut a, mut b } => {
            if start {
                a = line_endpoint(a, a - b, length)?;
            } else {
                b = line_endpoint(b, b - a, length)?;
            }
            Curve::Line { a, b }
        }
        &Curve::Arc {
            plane,
            radius,
            mut start_angle,
            mut end_angle,
        } => {
            let sweep = end_angle - start_angle;
            if !sweep.is_finite()
                || sweep.abs() <= EPS
                || !radius.is_finite()
                || radius.abs() <= EPS
            {
                return Err("The selected arc has no usable length or radius.".into());
            }
            let extra = length / radius.abs();
            if !extra.is_finite() || sweep.abs() + extra > TAU + 1e-12 {
                return Err("The extended arc must fit within one revolution.".into());
            }
            let angle = extra.min(TAU - sweep.abs()) * sweep.signum();
            let original = if start { start_angle } else { end_angle };
            if start {
                start_angle -= angle;
            } else {
                end_angle += angle;
            }
            if (if start { start_angle } else { end_angle }) == original {
                return Err("The arc extension is smaller than the angle precision.".into());
            }
            Curve::Arc {
                plane,
                radius,
                start_angle,
                end_angle,
            }
        }
        Curve::Polyline { points, .. } => {
            if points.len() < 2 || points.iter().any(|p| !p.is_finite()) {
                return Err("Cannot extend an invalid polyline.".into());
            }
            let i = if start { 0 } else { points.len() - 1 };
            let point = points[i];
            let neighbor = if start {
                points.iter().find(|p| p.distance(point) > EPS)
            } else {
                points.iter().rev().find(|p| p.distance(point) > EPS)
            }
            .ok_or("Cannot extend a degenerate polyline.")?;
            let mut points = points.clone();
            points[i] = line_endpoint(point, point - *neighbor, length)?;
            Curve::Polyline {
                points,
                closed: false,
            }
        }
        Curve::PolyCurve(poly) => {
            let mut segments = poly.segments().to_vec();
            let i = if start { 0 } else { segments.len() - 1 };
            let replacement = extend_one(&segments[i], length, start)?;
            match replacement {
                Curve::PolyCurve(replacement) => {
                    segments.splice(i..=i, replacement.segments().iter().cloned());
                }
                other => segments[i] = other,
            }
            Curve::PolyCurve(PolyCurve::new(segments, false)?)
        }
        Curve::Nurbs(_) => {
            let t = if start { 0.0 } else { 1.0 };
            let endpoint = curve.point_at(t);
            let (_, tangent) = Prepared::new(curve)?.position_and_tangent(t);
            let segments = if start {
                let extended = line_endpoint(endpoint, -tangent, length)?;
                vec![
                    Curve::Line {
                        a: extended,
                        b: endpoint,
                    },
                    curve.clone(),
                ]
            } else {
                let extended = line_endpoint(endpoint, tangent, length)?;
                vec![
                    curve.clone(),
                    Curve::Line {
                        a: endpoint,
                        b: extended,
                    },
                ]
            };
            Curve::PolyCurve(PolyCurve::new(segments, false)?)
        }
        Curve::Circle { .. } => return Err("Closed curves have no end to extend.".into()),
    };
    if !extended.point_at(0.0).is_finite() || !extended.point_at(1.0).is_finite() {
        return Err("Could not extend this curve within the supported numeric range.".into());
    }
    Ok(extended)
}

/// Extend an open curve by a positive distance at the given endpoint.
/// Arc ends keep the original radius. A NURBS end continues along its tangent.
pub fn extend_curve(curve: &Curve, length: f64, side: ExtendEnd) -> Result<Curve, String> {
    if !length.is_finite() || length <= 0.0 {
        return Err("Extension length must be finite and positive.".into());
    }
    if curve.is_closed() {
        return Err("Closed curves have no end to extend.".into());
    }
    match side {
        ExtendEnd::Start => extend_one(curve, length, true),
        ExtendEnd::End => extend_one(curve, length, false),
        ExtendEnd::Both => extend_one(&extend_one(curve, length, true)?, length, false),
    }
}
