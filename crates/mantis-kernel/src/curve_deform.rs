use crate::{Curve, Vec3};
use std::f64::consts::PI;

const STEP: f64 = PI / 12.0;
const MAX_CURVE_POINTS: usize = 65_536;

pub(crate) fn in_section(
    curve: &Curve,
    point_in_section: &impl Fn(Vec3) -> bool,
    perpendicular_extent: &impl Fn(Vec3, f64) -> bool,
) -> bool {
    match curve {
        Curve::Line { a, b } => point_in_section(*a) && point_in_section(*b),
        Curve::Polyline { points, .. } => points.iter().copied().all(point_in_section),
        Curve::Circle { plane, radius } | Curve::Arc { plane, radius, .. } => {
            point_in_section(plane.origin)
                && [plane.x_axis, plane.y_axis]
                    .iter()
                    .all(|axis| perpendicular_extent(*axis, *radius))
        }
        Curve::Nurbs(spline) => spline.control_points.iter().copied().all(point_in_section),
        Curve::PolyCurve(curve) => curve
            .segments()
            .iter()
            .all(|segment| in_section(segment, point_in_section, perpendicular_extent)),
    }
}

pub(crate) fn deform_curve_polyline(
    curve: &Curve,
    name: &str,
    phase: impl Fn(Vec3) -> Result<f64, String>,
    transform: impl Fn(Vec3, f64) -> Vec3,
) -> Result<Curve, String> {
    let sampling = Sampling {
        name,
        phase,
        transform,
    };
    let closed = curve.is_closed();
    let mut points = Vec::new();
    sampling.sample_curve(curve, &mut points)?;
    if !closed {
        let end = curve.point_at(1.0);
        points.push((sampling.transform)(end, (sampling.phase)(end)?));
    }
    if points.len() < 2 || points.iter().any(|point| !point.is_finite()) {
        return Err(format!("{name} needs a curve with finite points."));
    }
    Ok(Curve::Polyline { points, closed })
}

struct Sampling<'a, F, G> {
    name: &'a str,
    phase: F,
    transform: G,
}

impl<F, G> Sampling<'_, F, G>
where
    F: Fn(Vec3) -> Result<f64, String>,
    G: Fn(Vec3, f64) -> Vec3,
{
    fn sample_curve(&self, curve: &Curve, output: &mut Vec<Vec3>) -> Result<(), String> {
        match curve {
            Curve::Line { a, b } => self.sample_interval(|t| a.lerp(*b, t), output),
            Curve::Polyline { points, closed } => {
                let pairs = points.iter().zip(points.iter().cycle().skip(1));
                for (a, b) in pairs.take(points.len().saturating_sub(usize::from(!*closed))) {
                    self.sample_interval(|t| a.lerp(*b, t), output)?;
                }
                Ok(())
            }
            Curve::PolyCurve(curve) => {
                for segment in curve.segments() {
                    self.sample_curve(segment, output)?;
                }
                Ok(())
            }
            _ => {
                let mut parameters: Vec<_> = (0..=128).map(|i| f64::from(i) / 128.0).collect();
                if let Curve::Nurbs(spline) = curve {
                    let first = spline.knots[spline.degree];
                    let last = spline.knots[spline.control_points.len()];
                    parameters.extend(
                        spline
                            .knots
                            .iter()
                            .copied()
                            .filter(|k| first < *k && *k < last)
                            .map(|k| (k - first) / (last - first)),
                    );
                    parameters.sort_by(f64::total_cmp);
                    parameters.dedup();
                }
                for pair in parameters.windows(2) {
                    self.sample_interval(
                        |t| curve.point_at(pair[0] + t * (pair[1] - pair[0])),
                        output,
                    )?;
                }
                Ok(())
            }
        }
    }

    fn sample_interval(
        &self,
        point_at: impl Fn(f64) -> Vec3,
        output: &mut Vec<Vec3>,
    ) -> Result<(), String> {
        let span = ((self.phase)(point_at(1.0))? - (self.phase)(point_at(0.0))?).abs();
        let count = (span / STEP).ceil().max(1.0);
        if !span.is_finite() || count >= (MAX_CURVE_POINTS - output.len()) as f64 {
            return Err(format!(
                "{} exceeds the curve sampling limit. Use a longer axis or smaller angle.",
                self.name
            ));
        }
        let count = count as usize;
        for i in 0..count {
            let point = point_at(i as f64 / count as f64);
            output.push((self.transform)(point, (self.phase)(point)?));
        }
        Ok(())
    }
}
