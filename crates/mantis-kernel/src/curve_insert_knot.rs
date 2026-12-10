use super::{arc_to_nurbs, cumulative_lengths, polyline_effective, Curve, NurbsCurve, EPS};
use crate::polycurve::PolyCurve;
use crate::{Plane, Vec3};
use std::f64::consts::{FRAC_PI_2, TAU};

impl Curve {
    /// Add a control point at an interior normalized parameter without changing the curve's shape.
    pub fn insert_knot(&self, parameter: f64) -> Result<Self, String> {
        if !(0.0 < parameter && parameter < 1.0) {
            return Err("InsertKnot requires a parameter strictly between 0 and 1.".into());
        }
        let (spline, parameter) = match self {
            Curve::Line { a, b } => (linear_spline(vec![*a, *b])?, parameter),
            Curve::Polyline { points, closed } => (
                linear_spline(polyline_effective(points, *closed))?,
                parameter,
            ),
            Curve::Circle { plane, radius } => {
                circular_spline(plane, *radius, 0.0, TAU, parameter)?
            }
            Curve::Arc {
                plane,
                radius,
                start_angle,
                end_angle,
            } => circular_spline(plane, *radius, *start_angle, *end_angle, parameter)?,
            Curve::Nurbs(nurbs) => (nurbs.clone(), parameter),
            Curve::PolyCurve(curve) => {
                let (index, local) = curve.segment_parameter(parameter);
                let mut segments = curve.segments().to_vec();
                segments[index] = segments[index].insert_knot(local)?;
                return Ok(Self::PolyCurve(PolyCurve::new(
                    segments,
                    curve.is_closed(),
                )?));
            }
        };
        Ok(Self::Nurbs(insert_spline_knot(spline, parameter)?))
    }
}

pub(super) fn linear_spline(mut points: Vec<Vec3>) -> Result<NurbsCurve, String> {
    points.dedup();
    let (distances, length) = cumulative_lengths(&points);
    if !length.is_finite() || length <= 0.0 {
        return Err("InsertKnot requires a nonzero finite curve length.".into());
    }
    let mut knots = vec![0.0];
    knots.extend(distances.into_iter().map(|distance| distance / length));
    knots.push(1.0);
    Ok(NurbsCurve {
        degree: 1,
        weights: vec![1.0; points.len()],
        control_points: points,
        knots,
    })
}

fn circular_spline(
    plane: &Plane,
    radius: f64,
    start: f64,
    end: f64,
    parameter: f64,
) -> Result<(NurbsCurve, f64), String> {
    let sweep = (end - start).abs();
    if !radius.is_finite() || radius < EPS || !(EPS..=TAU + f64::EPSILON).contains(&sweep) {
        return Err("InsertKnot requires a finite circular arc with a positive radius.".into());
    }
    let spans = (sweep / FRAC_PI_2).ceil();
    let index = (spans * parameter).floor();
    let within_span = spans * parameter - index;
    // Match the angular pick location to the parameter of its exact rational quadratic arc.
    let half_angle = sweep / (2.0 * spans);
    let from_start = (half_angle * within_span).sin();
    let from_end = (half_angle * (1.0 - within_span)).sin();
    let mapped_parameter = (index + from_start / (from_start + from_end)) / spans;
    Ok((arc_to_nurbs(plane, radius, start, end), mapped_parameter))
}

fn insert_spline_knot(curve: NurbsCurve, parameter: f64) -> Result<NurbsCurve, String> {
    let NurbsCurve {
        degree,
        control_points,
        weights,
        mut knots,
    } = curve;
    let count = control_points.len();
    if degree == 0
        || degree > 64
        || degree >= count
        || count >= 100_000
        || knots.len() != count + degree + 1
        || weights.len() != count
        || control_points.iter().any(|point| !point.is_finite())
        || weights
            .iter()
            .any(|weight| !weight.is_finite() || *weight <= 0.0)
        || knots.iter().any(|knot| !knot.is_finite())
        || knots.windows(2).any(|pair| pair[0] > pair[1])
    {
        return Err(
            "InsertKnot requires a valid NURBS curve within the control-point and degree limits."
                .into(),
        );
    }
    let start = knots[degree];
    let end = knots[count];
    let u = start + parameter * (end - start);
    if !(start < u && u < end) {
        return Err(
            "InsertKnot requires an interior parameter distinct from either endpoint.".into(),
        );
    }
    let first = knots.partition_point(|&knot| knot < u);
    let last = knots.partition_point(|&knot| knot <= u);
    if last - first >= degree {
        return Err("InsertKnot cannot add to a knot whose multiplicity equals or exceeds the curve degree.".into());
    }
    let mut poles = control_points.into_iter().zip(weights).collect();
    super::trim::insert_knot_to_multiplicity(&mut knots, &mut poles, degree, u, last - first + 1)?;
    let (control_points, weights) = poles.into_iter().unzip();
    Ok(NurbsCurve {
        degree,
        control_points,
        weights,
        knots,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_knot_preserves_rational_and_periodic_evaluation() {
        let rational = Curve::Nurbs(NurbsCurve {
            degree: 2,
            control_points: vec![Vec3::X, Vec3::X + Vec3::Y, Vec3::Y],
            weights: vec![1.0, 0.5_f64.sqrt(), 1.0],
            knots: vec![2.0, 2.0, 2.0, 8.0, 8.0, 8.0],
        });
        let periodic = Curve::Nurbs(
            NurbsCurve::from_points(&[Vec3::X, Vec3::Y, -Vec3::X, -Vec3::Y, Vec3::Z], 3, true)
                .unwrap(),
        );
        for original in [rational, periodic] {
            let refined = original.insert_knot(0.31).unwrap();
            for step in 0..=100 {
                let t = f64::from(step) / 100.0;
                assert!(original.point_at(t).distance(refined.point_at(t)) < 1e-12);
            }
        }
    }

    #[test]
    fn insert_knot_places_the_new_knot_at_the_angular_pick() {
        let arc = Curve::Arc {
            plane: Plane::world_xy(),
            radius: 3.0,
            start_angle: 1.4,
            end_angle: -1.2,
        };
        let Curve::Nurbs(refined) = arc.insert_knot(0.18).unwrap() else {
            panic!("Expected the exact rational arc");
        };
        assert_eq!(refined.control_points.len(), 6);
        assert!(
            arc.point_at(0.18)
                .distance(refined.point_at(refined.knots[3]))
                < 1e-12
        );
        assert!(arc.insert_knot(0.5).is_err());
    }

    #[test]
    fn insert_knot_preserves_linear_length_parameterization() {
        let path = Curve::Polyline {
            points: vec![Vec3::ZERO, Vec3::X, Vec3::X + Vec3::Y * 4.0],
            closed: false,
        };
        let refined = path.insert_knot(0.3).unwrap();
        for step in 0..=100 {
            let t = f64::from(step) / 100.0;
            assert!(path.point_at(t).distance(refined.point_at(t)) < 1e-12);
        }
        assert!(path.insert_knot(0.2).is_err());
        assert!(path.insert_knot(f64::NAN).is_err());
    }
}
