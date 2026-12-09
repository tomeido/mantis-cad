//! Least-squares approximation with uniform clamped or periodic B-splines.

use super::{spline_basis, Curve, NurbsCurve, MAX_DEGREE, MAX_POINTS};
use crate::Vec3;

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
    /// Refit with the requested degree and check the deviation on an independent sample grid.
    pub fn refit(&self, tolerance: f64, degree: usize) -> Result<(Curve, f64), String> {
        if !tolerance.is_finite() || tolerance <= 0.0 || !(1..=MAX_DEGREE).contains(&degree) {
            return Err("FitCrv needs a positive tolerance and a degree from 1 to 11.".into());
        }
        const SAMPLE_COUNT: usize = 512;
        let mut count = degree + 1;
        loop {
            let (curve, mut deviation) = self.rebuild(count, degree, false)?;
            if deviation <= tolerance {
                for sample in 0..SAMPLE_COUNT {
                    let t = (sample as f64 + 0.5) / SAMPLE_COUNT as f64;
                    let separation = self.point_at(t).distance(curve.point_at(t));
                    if !separation.is_finite() {
                        return Err("FitCrv exceeded the numeric range.".into());
                    }
                    deviation = deviation.max(separation);
                }
                if deviation <= tolerance {
                    return Ok((curve, deviation));
                }
            }
            if count == MAX_POINTS {
                return Err(
                    "FitCrv could not reach the tolerance with up to 100 control points.".into(),
                );
            }
            count = (count + count.div_ceil(2)).min(MAX_POINTS);
        }
    }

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
            let (first, weights) = spline_basis(&spline, t);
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
    fn tolerance_curve_fit_preserves_closure_and_checked_deviation() {
        let circle = Curve::Circle {
            plane: Plane::world_xy(),
            radius: 5.0,
        };
        let (fitted, deviation) = circle.refit(0.02, 3).unwrap();
        assert!(fitted.is_closed());
        let Curve::Nurbs(spline) = &fitted else {
            panic!("expected fitted NURBS");
        };
        assert_eq!(spline.degree, 3);
        assert!(spline.weights.iter().all(|&weight| weight == 1.0));
        assert!(deviation < 0.02);
        for i in 0..=1000 {
            let t = i as f64 * 0.001;
            assert!(circle.point_at(t).distance(fitted.point_at(t)) < 0.02);
        }
        assert!(circle.refit(0.0, 3).is_err());

        let start = Vec3::new(1.0, 2.0, 3.0);
        let end = Vec3::new(3.0, 6.0, 0.0);
        let line = Curve::Line { a: start, b: end };
        let (fitted, deviation) = line.refit(1e-8, 3).unwrap();
        assert!(!fitted.is_closed());
        assert_eq!(fitted.point_at(0.0), start);
        assert_eq!(fitted.point_at(1.0), end);
        assert!(deviation < 1e-8);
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
