use super::{cumulative_lengths, polyline_effective, Curve, NurbsCurve};
use crate::polycurve::PolyCurve;
use crate::Vec3;
use std::f64::consts::TAU;

impl Curve {
    /// Keep the interval between two normalized parameters, preserving the
    /// original curve geometry and direction. The result again uses [0, 1].
    pub fn subcurve(&self, start: f64, end: f64) -> Result<Curve, String> {
        if !(0.0..=1.0).contains(&start) || !(0.0..=1.0).contains(&end) || start >= end {
            return Err("Subcurve parameters must satisfy 0 <= start < end <= 1.".into());
        }
        if start == 0.0 && end == 1.0 {
            return Ok(self.clone());
        }
        Ok(match self {
            Curve::Line { .. } => Curve::Line {
                a: self.point_at(start),
                b: self.point_at(end),
            },
            Curve::Polyline { points, closed } => {
                let points = polyline_effective(points, *closed);
                let (distances, length) = cumulative_lengths(&points);
                let mut trimmed = Vec::new();
                trimmed.push(self.point_at(start));
                trimmed.extend(
                    points
                        .iter()
                        .zip(distances)
                        .filter_map(|(&point, distance)| {
                            (distance > length * start && distance < length * end).then_some(point)
                        }),
                );
                trimmed.push(self.point_at(end));
                trimmed.dedup();
                if trimmed.len() == 1 {
                    trimmed.push(trimmed[0]);
                }
                Curve::Polyline {
                    points: trimmed,
                    closed: false,
                }
            }
            Curve::Circle { plane, radius } => Curve::Arc {
                plane: *plane,
                radius: *radius,
                start_angle: TAU * start,
                end_angle: TAU * end,
            },
            Curve::Arc {
                plane,
                radius,
                start_angle,
                end_angle,
            } => Curve::Arc {
                plane: *plane,
                radius: *radius,
                start_angle: start_angle + (end_angle - start_angle) * start,
                end_angle: start_angle + (end_angle - start_angle) * end,
            },
            Curve::Nurbs(curve) => Curve::Nurbs(trim_nurbs(curve, start, end)?),
            Curve::PolyCurve(curve) => {
                let (first_part, local_start) = curve.segment_parameter(start);
                let (last_part, local_end) = curve.segment_parameter(end);
                if first_part == last_part {
                    return curve.segments()[first_part].subcurve(local_start, local_end);
                }
                let mut segments = vec![curve.segments()[first_part].subcurve(local_start, 1.0)?];
                segments.extend_from_slice(&curve.segments()[first_part + 1..last_part]);
                if local_end > 0.0 {
                    segments.push(curve.segments()[last_part].subcurve(0.0, local_end)?);
                }
                if segments.len() == 1 {
                    return Ok(segments.pop().unwrap());
                }
                Curve::PolyCurve(PolyCurve::new(segments, false)?)
            }
        })
    }
}

fn trim_nurbs(curve: &NurbsCurve, start: f64, end: f64) -> Result<NurbsCurve, String> {
    let degree = curve.degree;
    let count = curve.control_points.len();
    if degree == 0
        || degree >= count
        || degree > 64
        || count > 100_000
        || curve.knots.len() != count + degree + 1
        || curve.weights.len() != count
        || !curve.knots.windows(2).all(|pair| pair[0] <= pair[1])
        || curve.knots.iter().any(|u| !u.is_finite())
        || curve.weights.iter().any(|w| !w.is_finite() || *w <= 0.0)
        || curve.control_points.iter().any(|point| !point.is_finite())
    {
        return Err(
            "Subcurve requires a valid NURBS curve with at most 100,000 points and degree 64."
                .into(),
        );
    }
    let domain_start = curve.knots[degree];
    let domain_end = curve.knots[count];
    let length = domain_end - domain_start;
    if !length.is_finite() || length <= 0.0 {
        return Err("Subcurve requires a finite nonempty knot domain.".into());
    }
    let lower = domain_start + length * start;
    let upper = if end == 1.0 {
        domain_end
    } else {
        domain_start + length * end
    };
    if lower >= upper {
        return Err("Subcurve interval is below the knot resolution.".into());
    }

    let mut knots = curve.knots.clone();
    let mut poles = curve
        .control_points
        .iter()
        .copied()
        .zip(curve.weights.iter().copied())
        .collect();
    // Clamping both ends by knot insertion makes the retained knot run
    // correspond to a contiguous range of poles. Insertion preserves shape.
    clamp_knot(&mut knots, &mut poles, degree, lower)?;
    clamp_knot(&mut knots, &mut poles, degree, upper)?;
    let first = knots.partition_point(|&k| k < lower);
    let last = knots.partition_point(|&k| k <= upper);
    let count = last - first - degree - 1;
    let (control_points, weights) = poles[first..first + count].iter().copied().unzip();
    Ok(NurbsCurve {
        degree,
        control_points,
        weights,
        knots: knots[first..last].to_vec(),
    })
}

pub(super) fn clamp_knot(
    knots: &mut Vec<f64>,
    poles: &mut Vec<(Vec3, f64)>,
    degree: usize,
    u: f64,
) -> Result<(), String> {
    insert_knot_to_multiplicity(knots, poles, degree, u, degree + 1)
}

pub(super) fn insert_knot_to_multiplicity(
    knots: &mut Vec<f64>,
    poles: &mut Vec<(Vec3, f64)>,
    degree: usize,
    u: f64,
    multiplicity: usize,
) -> Result<(), String> {
    let first = knots.partition_point(|&k| k < u);
    let mut end = knots.partition_point(|&k| k <= u);
    if end - first > degree + 1 {
        return Err("Knot multiplicity exceeds the NURBS degree plus one.".into());
    }
    while end - first < multiplicity {
        let span = end - 1;
        let left = span - degree;
        let right = first - 1;
        if left > right || right >= poles.len() {
            return Err("Knot span is outside the control points.".into());
        }
        // Walk backwards so each blend reads the previous pole vector.
        poles.insert(right + 1, poles[right]);
        for i in (left + 1..=right).rev() {
            let blend = (u - knots[i]) / (knots[i + degree] - knots[i]);
            let (a, wa) = poles[i - 1];
            let (b, wb) = poles[i];
            let weight = (1.0 - blend) * wa + blend * wb;
            let fraction = blend * wb / weight;
            let point = a * (1.0 - fraction) + b * fraction;
            if !point.is_finite() || !weight.is_finite() || weight <= 0.0 {
                return Err("Knot insertion exceeded the numeric range.".into());
            }
            poles[i] = (point, weight);
        }
        knots.insert(end, u);
        end += 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Plane;

    fn assert_interval(curve: &Curve, start: f64, end: f64) {
        let trimmed = curve.subcurve(start, end).unwrap();
        for i in 0..=64 {
            let t = f64::from(i) / 64.0;
            let expected = curve.point_at(start + (end - start) * t);
            let actual = trimmed.point_at(t);
            assert!(
                actual.distance(expected) < 1e-10,
                "{t}: {actual:?} != {expected:?}"
            );
        }
    }

    #[test]
    fn extracts_weighted_and_periodic_nurbs_without_resampling() {
        let source = NurbsCurve {
            degree: 2,
            control_points: vec![Vec3::X, Vec3::X + Vec3::Y, Vec3::Y],
            weights: vec![1.0, 0.5_f64.sqrt(), 1.0],
            knots: vec![2.0, 2.0, 2.0, 8.0, 8.0, 8.0],
        };
        let arc = Curve::Nurbs(source);
        assert_interval(&arc, 0.2, 0.75);
        assert_interval(&arc, 0.0, 0.3);
        assert_interval(&arc, 0.6, 1.0);

        let points = [Vec3::X, Vec3::Y, -Vec3::X, -Vec3::Y, Vec3::Z];
        let periodic = Curve::Nurbs(NurbsCurve::from_points(&points, 3, true).unwrap());
        assert_interval(&periodic, 0.18, 0.7);
        assert_interval(&periodic, 0.0, 0.4);
        assert_interval(&periodic, 0.6, 1.0);
    }

    #[test]
    fn cuts_across_a_join_without_flattening_the_arc() {
        let arc = Curve::Arc {
            plane: Plane::world_xy(),
            radius: 1.0,
            start_angle: 0.0,
            end_angle: TAU / 4.0,
        };
        let line = Curve::Line {
            a: Vec3::ZERO,
            b: Vec3::X,
        };
        let joined = Curve::PolyCurve(PolyCurve::new(vec![line, arc], false).unwrap());
        assert_interval(&joined, 0.25, 0.75);
        let pieces = joined.subcurve(0.25, 0.75).unwrap().exploded();
        assert!(matches!(
            &pieces[..],
            [Curve::Line { .. }, Curve::Arc { .. }]
        ));
        assert!(matches!(
            joined.subcurve(0.0, 0.5).unwrap(),
            Curve::Line { .. }
        ));
        assert!(matches!(
            joined.subcurve(0.6, 0.9).unwrap(),
            Curve::Arc { .. }
        ));
        assert!(joined.subcurve(0.8, 0.6).is_err());
    }
}
