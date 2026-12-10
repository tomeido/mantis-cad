use super::{polyline_effective, Curve, NurbsCurve};
use crate::{BBox, Vec3};
use std::borrow::Cow;

type Pole = (Vec3, f64);

impl Curve {
    /// Remove one interior knot with a bound on the model-space change.
    pub fn remove_knot(&self, parameter: f64, tolerance: f64) -> Result<Self, String> {
        if !(0.0 < parameter && parameter < 1.0) {
            return Err("RemoveKnot needs a normalized parameter strictly between 0 and 1.".into());
        }
        if !tolerance.is_finite() || tolerance < 0.0 {
            return Err("RemoveKnot needs a finite, nonnegative tolerance.".into());
        }
        let spline = match self {
            Self::Nurbs(spline) => Cow::Borrowed(spline),
            Self::Polyline { points, closed } => Cow::Owned(super::insert_knot::linear_spline(
                polyline_effective(points, *closed),
            )?),
            _ => return Err("Select a NURBS curve or polyline with an interior knot.".into()),
        };
        let result = Self::Nurbs(remove_from_spline(&spline, parameter, tolerance)?);
        if !result.has_valid_structure() || (self.is_closed() && !result.is_closed()) {
            return Err(
                "Removing the knot would produce an invalid curve or open its seam.".into(),
            );
        }
        Ok(result)
    }

    /// Simplify repeated interior knots while respecting one total tolerance.
    pub fn remove_multiple_knots(
        &self,
        tolerance: f64,
        remove_fully_multiple: bool,
    ) -> Result<Self, String> {
        if !tolerance.is_finite() || tolerance < 0.0 {
            return Err("RemoveMultiKnot needs a finite, nonnegative tolerance.".into());
        }
        let spline = match self {
            Self::Nurbs(spline) => Cow::Borrowed(spline),
            Self::Polyline { points, closed } => Cow::Owned(super::insert_knot::linear_spline(
                polyline_effective(points, *closed),
            )?),
            _ => return Err("Select a NURBS curve or polyline with interior knots.".into()),
        };
        let (start, end) = knot_domain(&spline)?;
        let mut changes = Vec::new();
        let interior = &spline.knots[spline.degree + 1..spline.control_points.len()];
        for run in interior.chunk_by(|a, b| a == b) {
            let knot = run[0];
            if knot <= start || knot >= end {
                continue;
            }
            let full = run.len() >= spline.degree;
            if full && !remove_fully_multiple {
                continue;
            }
            let remaining = usize::from(spline.degree > 1);
            let removals = run.len().saturating_sub(remaining);
            if removals > 0 {
                changes.push((knot, removals));
            }
        }
        let attempts: usize = changes.iter().map(|(_, count)| count).sum();
        if attempts == 0 {
            return Err("The curve has no eligible repeated interior knots.".into());
        }
        let step_tolerance = tolerance / attempts as f64;
        let was_closed = self.is_closed();
        let mut simplified = spline.into_owned();
        let original_count = simplified.control_points.len();
        for (knot, count) in changes {
            for _ in 0..count {
                let Ok(removed) = remove_known_knot(&simplified, knot, step_tolerance) else {
                    break;
                };
                let candidate = Curve::Nurbs(removed);
                if !candidate.has_valid_structure() || (was_closed && !candidate.is_closed()) {
                    break;
                }
                let Curve::Nurbs(removed) = candidate else {
                    unreachable!()
                };
                simplified = removed;
            }
        }
        if simplified.control_points.len() == original_count {
            return Err("No eligible knots can be removed within the total tolerance.".into());
        }
        Ok(Self::Nurbs(simplified))
    }
}

fn remove_from_spline(
    spline: &NurbsCurve,
    parameter: f64,
    tolerance: f64,
) -> Result<NurbsCurve, String> {
    let degree = spline.degree;
    let count = spline.control_points.len();
    let (start, end) = knot_domain(spline)?;
    let extent = end - start;
    let distance = |knot: f64| ((knot - start) / extent - parameter).abs();
    let u = spline.knots[degree + 1..count]
        .iter()
        .copied()
        .filter(|&knot| start < knot && knot < end)
        .min_by(|&a, &b| distance(a).total_cmp(&distance(b)))
        .filter(|&knot| distance(knot) <= 1e-8)
        .ok_or("No interior knot exists at this normalized parameter.")?;
    remove_known_knot(spline, u, tolerance)
}

fn knot_domain(spline: &NurbsCurve) -> Result<(f64, f64), String> {
    let degree = spline.degree;
    let count = spline.control_points.len();
    if !spline.has_valid_data() || degree > 64 || count <= degree + 1 {
        return Err("Knot removal needs a valid curve with an interior knot.".into());
    }
    let start = spline.knots[degree];
    let end = spline.knots[count];
    let extent = end - start;
    if !extent.is_finite() || extent <= 0.0 {
        return Err("Knot removal needs a finite knot domain.".into());
    }
    Ok((start, end))
}

fn remove_known_knot(spline: &NurbsCurve, u: f64, tolerance: f64) -> Result<NurbsCurve, String> {
    let degree = spline.degree;
    let first = spline.knots.partition_point(|&knot| knot < u);
    let end = spline.knots.partition_point(|&knot| knot <= u);
    let multiplicity = end - first;
    if multiplicity > degree + 1 {
        return Err("Knot multiplicity exceeds the curve degree plus one.".into());
    }
    let mut knots = spline.knots.clone();
    knots.remove(end - 1);
    let left = end - 2 - degree;
    let right = first - 1;
    let blend = |i: usize| (u - knots[i]) / (knots[i + degree] - knots[i]);

    let original: Vec<_> = spline
        .control_points
        .iter()
        .copied()
        .zip(spline.weights.iter().copied())
        .collect();
    let mut poles = original.clone();
    poles.remove(right);
    if left == right {
        let (a, wa) = original[left];
        let (b, wb) = original[left + 1];
        poles[left] = (a * 0.5 + b * 0.5, wa * 0.5 + wb * 0.5);
    } else {
        // The left coefficients decrease across the span. Solve toward the
        // middle from both ends so each unknown has coefficient at least 1/2.
        let split = (left + 1..right).find(|&i| blend(i) < 0.5).unwrap_or(right);
        for i in left + 1..split {
            poles[i] = unblend(original[i], poles[i - 1], blend(i))?;
        }
        for i in (split..right).rev() {
            poles[i] = unblend(original[i + 1], poles[i + 1], 1.0 - blend(i + 1))?;
        }
    }

    // Knot insertion changes the control representation but preserves the
    // candidate curve. Compare it to the source in their common basis.
    let mut refined = poles.clone();
    let mut refined_knots = knots.clone();
    super::trim::insert_knot_to_multiplicity(
        &mut refined_knots,
        &mut refined,
        degree,
        u,
        multiplicity,
    )?;
    ensure_deviation(&original, &refined, tolerance)?;

    let (control_points, weights) = poles.into_iter().unzip();
    Ok(NurbsCurve {
        degree,
        control_points,
        weights,
        knots,
    })
}

fn unblend((point, weight): Pole, (known, known_weight): Pole, alpha: f64) -> Result<Pole, String> {
    let weighted_unknown = weight - (1.0 - alpha) * known_weight;
    let recovered_weight = weighted_unknown / alpha;
    let recovered = known + (point - known) * (weight / weighted_unknown);
    if !recovered.is_finite() || !recovered_weight.is_finite() || recovered_weight <= 0.0 {
        return Err("Removing the knot cannot preserve finite positive curve weights.".into());
    }
    Ok((recovered, recovered_weight))
}

fn ensure_deviation(source: &[Pole], refined: &[Pole], tolerance: f64) -> Result<(), String> {
    let mut point_error = 0.0_f64;
    let mut minimum_ratio = f64::INFINITY;
    let mut maximum_ratio = 0.0_f64;
    for (&(point, weight), &(other, other_weight)) in source.iter().zip(refined) {
        point_error = point_error.max(point.distance(other));
        let ratio = weight / other_weight;
        minimum_ratio = minimum_ratio.min(ratio);
        maximum_ratio = maximum_ratio.max(ratio);
    }
    let bounds = BBox::from_points(refined.iter().map(|(point, _)| point));
    // Positive B-spline bases make equal-weight error a convex combination
    // of pole differences. Reweighting adds at most the ratio spread times
    // the refined control points' diameter.
    let spread = maximum_ratio / minimum_ratio - 1.0;
    let weight_error = if spread == 0.0 {
        0.0
    } else {
        spread * bounds.diagonal()
    };
    let scale = [
        bounds.min.x,
        bounds.min.y,
        bounds.min.z,
        bounds.max.x,
        bounds.max.y,
        bounds.max.z,
    ]
    .into_iter()
    .map(f64::abs)
    .fold(0.0_f64, f64::max);
    let error = point_error + weight_error;
    if !error.is_finite() || error > tolerance + scale * (64.0 * f64::EPSILON) {
        return Err(format!("Removing this knot can deviate by {error} model units. Increase the tolerance or keep the knot."));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_inserted_rational_knot_and_keeps_the_curve_parameterization() {
        let original = Curve::Nurbs(NurbsCurve {
            degree: 2,
            control_points: vec![Vec3::X, Vec3::X + Vec3::Y, Vec3::Y],
            weights: vec![1.0, 0.5_f64.sqrt(), 1.0],
            knots: vec![2.0, 2.0, 2.0, 8.0, 8.0, 8.0],
        });
        let refined = original.insert_knot(0.31).unwrap();
        let restored = refined.remove_knot(0.31, 1e-12).unwrap();
        assert_eq!(restored.control_vertices().unwrap().len(), 3);
        for step in 0..=64 {
            let t = f64::from(step) / 64.0;
            assert!(restored.point_at(t).distance(original.point_at(t)) < 1e-12);
        }
    }

    #[test]
    fn batch_removal_simplifies_duplicates_and_can_preserve_fully_multiple_knots() {
        let source = Curve::Nurbs(
            NurbsCurve::from_points(&[Vec3::ZERO, Vec3::Y, Vec3::X, Vec3::X + Vec3::Y], 3, false)
                .unwrap(),
        );
        let mut refined = source.clone();
        for knot in [0.25, 0.25, 0.75, 0.75, 0.75] {
            refined = refined.insert_knot(knot).unwrap();
        }
        for (full, expected) in [(false, 3), (true, 1)] {
            let simplified = refined.remove_multiple_knots(1e-10, full).unwrap();
            let Curve::Nurbs(spline) = &simplified else {
                panic!("expected NURBS")
            };
            assert_eq!(spline.knots.iter().filter(|&&knot| knot == 0.25).count(), 1);
            assert_eq!(
                spline.knots.iter().filter(|&&knot| knot == 0.75).count(),
                expected
            );
            for step in 0..=64 {
                let t = f64::from(step) / 64.0;
                assert!(simplified.point_at(t).distance(source.point_at(t)) < 1e-11);
            }
        }
    }

    #[test]
    fn knot_removal_requires_tolerance_for_a_polyline_corner() {
        let corner = Curve::Polyline {
            points: vec![Vec3::ZERO, Vec3::X, Vec3::X + Vec3::Y],
            closed: false,
        };
        assert!(corner.remove_knot(0.5, 0.1).is_err());
        assert!(corner.remove_knot(0.4, 10.0).is_err());
        let reduced = corner.remove_knot(0.5, 0.71).unwrap();
        assert_eq!(reduced.control_vertices().unwrap().len(), 2);
        assert_eq!(reduced.point_at(0.5), (Vec3::X + Vec3::Y) * 0.5);
    }
}
