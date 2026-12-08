//! Least-squares approximation with uniform clamped or periodic B-splines.

use super::{Curve, NurbsCurve};
use crate::Vec3;

const MAX_DEGREE: usize = 11;
const MAX_POINTS: usize = 100;

/// Evaluate the local nonzero B-spline basis over the normalized domain.
fn basis(curve: &NurbsCurve, t: f64) -> (usize, [f64; MAX_DEGREE + 1]) {
    let degree = curve.degree;
    let count = curve.control_points.len();
    let knots = &curve.knots;
    let parameter = knots[degree] + t * (knots[count] - knots[degree]);
    let span = degree + knots[degree + 1..count].partition_point(|&knot| knot <= parameter);
    let mut values = [0.0; MAX_DEGREE + 1];
    values[0] = 1.0;
    for level in 1..=degree {
        let mut previous = 0.0;
        for (index, weight) in values[..level].iter_mut().enumerate() {
            let left = parameter - knots[span + 1 + index - level];
            let right = knots[span + index + 1] - parameter;
            let fraction = *weight / (left + right);
            *weight = previous + right * fraction;
            previous = left * fraction;
        }
        values[level] = previous;
    }
    (span - degree, values)
}

fn solve(mut gram: Vec<Vec<f64>>, mut coordinates: Vec<Vec3>) -> Result<Vec<Vec3>, String> {
    // Factor the sample Gram matrix into its lower Cholesky factor.
    for i in 0..gram.len() {
        for j in 0..=i {
            let correction = gram[i][..j]
                .iter()
                .zip(&gram[j])
                .map(|(a, b)| a * b)
                .sum::<f64>();
            let entry = gram[i][j] - correction;
            if i == j {
                if !entry.is_finite() || entry <= 1e-14 {
                    return Err("Rebuild could not fit a stable spline for these settings.".into());
                }
                gram[i][j] = entry.sqrt();
            } else {
                gram[i][j] = entry / gram[j][j];
            }
        }
    }
    for i in 0..coordinates.len() {
        let mut coordinate = coordinates[i];
        for (weight, value) in gram[i].iter().zip(&coordinates[..i]) {
            coordinate = coordinate - *value * *weight;
        }
        coordinates[i] = coordinate / gram[i][i];
    }
    for i in (0..coordinates.len()).rev() {
        let mut coordinate = coordinates[i];
        for (row, value) in gram[i + 1..].iter().zip(&coordinates[i + 1..]) {
            coordinate = coordinate - *value * row[i];
        }
        coordinates[i] = coordinate / gram[i][i];
    }
    Ok(coordinates)
}

impl Curve {
    /// Fit a uniform, nonrational NURBS curve with the requested number of
    /// distinct control points and degree. Return the largest observed
    /// separation at matched parameters on an independent sample grid.
    pub fn rebuild(
        &self,
        count: usize,
        degree: usize,
        preserve_tangents: bool,
    ) -> Result<(Curve, f64), String> {
        if !(1..=MAX_DEGREE).contains(&degree) || !(degree + 1..=MAX_POINTS).contains(&count) {
            return Err(
                "Rebuild needs degree 1–11 and from degree + 1 to 100 control points.".into(),
            );
        }
        let closed = self.is_closed();
        if preserve_tangents && (closed || degree < 2 || count < 4) {
            return Err("End tangents need an open curve, degree 2 or higher, and at least four control points.".into());
        }
        let origin = self.point_at(0.0);
        let end_point = self.point_at(1.0);
        let end = end_point - origin;
        if !origin.is_finite() || !end.is_finite() {
            return Err("Rebuild requires finite input geometry.".into());
        }
        let mut controls = vec![Vec3::ZERO; count];
        let mut range = 0..count;
        if !closed {
            controls[count - 1] = end;
            range = 1..count - 1;
        }
        if preserve_tangents {
            let step = 1e-5;
            let start_handle = self.point_at(step).distance(origin);
            let end_handle = self.point_at(1.0 - step).distance(end_point);
            let start_direction = self.tangent_at(0.0);
            let end_direction = self.tangent_at(1.0);
            if !start_handle.is_finite()
                || !end_handle.is_finite()
                || start_direction == Vec3::ZERO
                || end_direction == Vec3::ZERO
                || start_handle == 0.0
                || end_handle == 0.0
            {
                return Err("Rebuild could not resolve both end tangents.".into());
            }
            let scale = step * (degree * (count - degree)) as f64;
            controls[1] = start_direction * (start_handle / scale);
            controls[count - 2] = end - end_direction * (end_handle / scale);
            range = 2..count - 2;
        }
        let mut spline = NurbsCurve::from_points(&controls, degree, closed)
            .ok_or("Rebuild needs at least two control points.")?;
        let free = range.len();
        let mut gram = vec![vec![0.0; free]; free];
        let mut coordinates = vec![Vec3::ZERO; free];
        let samples = (count * 8).max(32);
        let mut distinct_sample = end.length_sq() > 0.0;
        for sample in 0..samples {
            let t = (sample as f64 + 0.5) / samples as f64;
            let mut residual = self.point_at(t) - origin;
            if !residual.is_finite() {
                return Err("Rebuild requires finite input geometry.".into());
            }
            distinct_sample |= residual.length_sq() > 0.0;
            let (first, weights) = basis(&spline, t);
            let weights = weights[..=degree]
                .iter()
                .enumerate()
                .map(|(i, &value)| ((first + i) % count, value));
            for (i, value) in weights.clone().filter(|(i, _)| !range.contains(i)) {
                residual = residual - controls[i] * value;
            }
            for (i, value) in weights.clone().filter(|(i, _)| range.contains(i)) {
                let row = i - range.start;
                coordinates[row] = coordinates[row] + residual * value;
                for (j, other) in weights
                    .clone()
                    .filter(|(j, _)| *j <= i && range.contains(j))
                {
                    gram[row][j - range.start] += value * other;
                }
            }
        }
        if !distinct_sample {
            return Err("Rebuild requires a curve with nonzero length.".into());
        }
        controls[range].copy_from_slice(&solve(gram, coordinates)?);
        for (i, point) in spline.control_points.iter_mut().enumerate() {
            *point = controls[i % count] + origin;
            if !point.is_finite() {
                return Err("Rebuild exceeded the numeric range.".into());
            }
        }
        if !closed {
            spline.control_points[count - 1] = end_point;
        }
        let result = Curve::Nurbs(spline);
        let mut deviation: f64 = 0.0;
        for sample in 0..=samples {
            let t = sample as f64 / samples as f64;
            let separation = self.point_at(t).distance(result.point_at(t));
            if !separation.is_finite() {
                return Err("Rebuild exceeded the numeric range.".into());
            }
            deviation = deviation.max(separation);
        }
        Ok((result, deviation))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Plane;

    #[test]
    fn straight_input_rebuilds_with_the_requested_structure() {
        let source = Curve::Line {
            a: Vec3::new(1.0e7, -2.0, 3.0),
            b: Vec3::new(1.0e7 + 4.0, 7.0, -1.0),
        };
        let (result, deviation) = source.rebuild(20, 11, false).unwrap();
        let Curve::Nurbs(spline) = &result else {
            panic!("expected rebuilt NURBS");
        };
        assert_eq!(spline.control_points.len(), 20);
        assert_eq!(spline.degree, 11);
        assert_eq!(result.point_at(0.0), source.point_at(0.0));
        assert_eq!(result.point_at(1.0), source.point_at(1.0));
        assert!(deviation < 1e-7, "{deviation}");
    }

    #[test]
    fn closed_circle_rebuilds_to_a_periodic_curve() {
        let source = Curve::Circle {
            plane: Plane::world_xy(),
            radius: 5.0,
        };
        let (result, deviation) = source.rebuild(12, 3, false).unwrap();
        let Curve::Nurbs(spline) = &result else {
            panic!("expected rebuilt NURBS");
        };
        assert_eq!(&spline.control_points[..3], &spline.control_points[12..]);
        assert!(result.is_closed());
        assert!(result.tangent_at(0.0).dot(result.tangent_at(1.0)) > 0.999_999);
        assert!(deviation < 0.003, "{deviation}");
    }

    #[test]
    fn open_curve_preserves_end_tangent_directions_when_requested() {
        let source = Curve::Arc {
            plane: Plane::world_xy(),
            radius: 2.0,
            start_angle: 0.0,
            end_angle: 3.0,
        };
        let (result, deviation) = source.rebuild(8, 3, true).unwrap();
        assert_eq!(result.point_at(0.0), source.point_at(0.0));
        assert_eq!(result.point_at(1.0), source.point_at(1.0));
        for t in [0.0, 1.0] {
            assert!(result.tangent_at(t).dot(source.tangent_at(t)) > 1.0 - 1e-8);
        }
        assert!(deviation < 0.01, "{deviation}");
        assert!(source.rebuild(4, 4, false).is_err());
    }
}
