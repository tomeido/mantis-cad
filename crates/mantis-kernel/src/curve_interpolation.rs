//! Global B-spline interpolation at prescribed points.

use super::{spline_basis, Curve, NurbsCurve, MAX_DEGREE, MAX_POINTS};
use crate::Vec3;

#[derive(Clone, Copy, Debug, Default)]
pub enum KnotSpacing {
    Uniform,
    #[default]
    Chord,
    Centripetal,
}

impl KnotSpacing {
    fn step(self, distance: f64) -> f64 {
        match self {
            Self::Uniform => 1.0,
            Self::Chord => distance,
            Self::Centripetal => distance.sqrt(),
        }
    }
}

fn distance(a: Vec3, b: Vec3) -> f64 {
    let d = a - b;
    d.x.hypot(d.y).hypot(d.z)
}

fn parameters(points: &[Vec3], closed: bool, spacing: KnotSpacing) -> Result<Vec<f64>, String> {
    let mut parameters = vec![0.0];
    let count = points.len();
    for i in 1..count + usize::from(closed) {
        let length = distance(points[i - 1], points[i % count]);
        if !length.is_finite() || length == 0.0 {
            return Err("InterpCrv needs distinct, finite consecutive points.".into());
        }
        parameters.push(parameters[i - 1] + spacing.step(length));
    }
    let end = *parameters.last().unwrap();
    for parameter in &mut parameters {
        *parameter /= end;
    }
    if !end.is_finite() || parameters.windows(2).any(|w| w[0] >= w[1]) {
        return Err("InterpCrv point spacing exceeds the numeric range.".into());
    }
    if closed {
        parameters.pop();
    }
    Ok(parameters)
}

fn clamped_knots(parameters: &[f64], degree: usize) -> Vec<f64> {
    let count = parameters.len();
    let mut knots = vec![0.0; degree + 1];
    for i in 1..count - degree {
        knots.push(parameters[i..i + degree].iter().sum::<f64>() / degree as f64);
    }
    knots.resize(count + degree + 1, 1.0);
    knots
}

fn periodic_knots(parameters: &[f64], degree: usize) -> Vec<f64> {
    let count = parameters.len() as isize;
    let degree = degree as isize;
    (-degree..=count + degree)
        .map(|i| parameters[i.rem_euclid(count) as usize] + i.div_euclid(count) as f64)
        .collect()
}

fn interpolation_matrix(spline: &NurbsCurve, parameters: &[f64]) -> Vec<Vec<f64>> {
    let count = parameters.len();
    let mut matrix = vec![vec![0.0; count]; count];
    for (row, &t) in matrix.iter_mut().zip(parameters) {
        let (first, weights) = spline_basis(spline, t);
        for (i, &weight) in weights[..=spline.degree].iter().enumerate() {
            row[(first + i) % count] += weight;
        }
    }
    matrix
}

fn solve(mut matrix: Vec<Vec<f64>>, mut rhs: Vec<Vec3>) -> Result<Vec<Vec3>, String> {
    for i in 0..matrix.len() {
        let pivot = (i..matrix.len())
            .max_by(|&a, &b| matrix[a][i].abs().total_cmp(&matrix[b][i].abs()))
            .unwrap();
        let divisor = matrix[pivot][i];
        if !divisor.is_finite() || divisor.abs() < 1e-12 {
            return Err(
                "InterpCrv could not resolve a stable spline for these points and settings.".into(),
            );
        }
        matrix.swap(i, pivot);
        rhs.swap(i, pivot);
        let (previous, remainder) = matrix.split_at_mut(i + 1);
        let pivot_row = &previous[i];
        for (j, row) in remainder.iter_mut().enumerate() {
            let ratio = row[i] / divisor;
            if ratio == 0.0 {
                continue;
            }
            for (entry, coefficient) in row[i + 1..].iter_mut().zip(&pivot_row[i + 1..]) {
                *entry -= ratio * coefficient;
            }
            let target = i + j + 1;
            rhs[target] = rhs[target] - rhs[i] * ratio;
        }
    }
    for i in (0..matrix.len()).rev() {
        let mut value = rhs[i];
        for (&weight, &point) in matrix[i][i + 1..].iter().zip(&rhs[i + 1..]) {
            value = value - point * weight;
        }
        rhs[i] = value / matrix[i][i];
    }
    Ok(rhs)
}

pub(crate) struct UniformSplineFit {
    template: NurbsCurve,
    matrix: Vec<Vec<f64>>,
    parameters: Vec<f64>,
}

impl UniformSplineFit {
    /// The surface grid supplies validated counts and degrees for each axis.
    pub(crate) fn new(count: usize, degree: usize) -> Self {
        let parameters: Vec<_> = (0..count).map(|i| i as f64 / (count - 1) as f64).collect();
        let template = NurbsCurve {
            degree,
            knots: clamped_knots(&parameters, degree),
            control_points: vec![Vec3::ZERO; count],
            weights: vec![1.0; count],
        };
        let matrix = interpolation_matrix(&template, &parameters);
        Self {
            template,
            matrix,
            parameters,
        }
    }

    pub(crate) fn fit(&self, samples: &[Vec3]) -> Result<NurbsCurve, String> {
        let origin = samples[0];
        let scale = samples
            .iter()
            .map(|&sample| distance(origin, sample))
            .fold(0.0, f64::max);
        if !scale.is_finite() {
            return Err("Point grid coordinates exceed the numeric range.".into());
        }
        let mut spline = self.template.clone();
        if scale == 0.0 {
            spline.control_points.fill(origin);
            return Ok(spline);
        }
        let normalized: Vec<_> = samples
            .iter()
            .map(|&sample| (sample - origin) / scale)
            .collect();
        spline.control_points = solve(self.matrix.clone(), normalized.clone())
            .map_err(|_| "Could not interpolate the point grid at the requested degree.")?;
        if self.parameters.iter().zip(normalized).any(|(&t, sample)| {
            let error = distance(spline.point_at(t), sample);
            !error.is_finite() || error > 1e-8
        }) {
            return Err("Could not interpolate the point grid at the requested degree.".into());
        }
        for control in &mut spline.control_points {
            *control = origin + *control * scale;
            if !control.is_finite() {
                return Err("Point grid controls exceed the numeric range.".into());
            }
        }
        spline.control_points[0] = origin;
        *spline.control_points.last_mut().unwrap() = samples[samples.len() - 1];
        Ok(spline)
    }
}

fn elevate_bezier(mut controls: Vec<Vec3>, degree: usize) -> Vec<Vec3> {
    while controls.len() <= degree {
        let count = controls.len();
        let mut elevated = Vec::with_capacity(count + 1);
        elevated.push(controls[0]);
        for (i, pair) in controls.windows(2).enumerate() {
            let weight = (i + 1) as f64 / count as f64;
            elevated.push(pair[0] * weight + pair[1] * (1.0 - weight));
        }
        elevated.push(controls[count - 1]);
        controls = elevated;
    }
    controls
}

impl Curve {
    /// Build a nonrational NURBS passing through the supplied fit points.
    /// Closed curves use a periodic knot vector and an odd degree.
    pub fn interpolate(
        points: &[Vec3],
        degree: usize,
        closed: bool,
        spacing: KnotSpacing,
    ) -> Result<Curve, String> {
        if !(2..=MAX_POINTS).contains(&points.len()) || !(1..=MAX_DEGREE).contains(&degree) {
            return Err("InterpCrv needs 2 to 100 points and degree 1 to 11.".into());
        }
        if points.iter().any(|p| !p.is_finite()) {
            return Err("InterpCrv needs finite points.".into());
        }
        let points = if closed && points.first() == points.last() {
            &points[..points.len() - 1]
        } else {
            points
        };
        let count = points.len();
        if closed && (count < 3 || degree.is_multiple_of(2)) {
            return Err("Closed InterpCrv needs at least three points and an odd degree.".into());
        }
        let ts = parameters(points, closed, spacing)?;
        let origin = points[0];
        let scale = points
            .iter()
            .map(|&point| distance(origin, point))
            .fold(0.0, f64::max);
        if !scale.is_finite() || scale == 0.0 {
            return Err("InterpCrv points exceed the numeric range.".into());
        }
        let normalized: Vec<_> = points
            .iter()
            .map(|&point| (point - origin) / scale)
            .collect();
        let fit_degree = if closed {
            degree
        } else {
            degree.min(count - 1)
        };
        let control_count = count + if closed { degree } else { 0 };
        let mut spline = NurbsCurve {
            degree: fit_degree,
            control_points: vec![Vec3::ZERO; control_count],
            knots: if closed {
                periodic_knots(&ts, degree)
            } else {
                clamped_knots(&ts, fit_degree)
            },
            weights: vec![1.0; control_count],
        };
        let matrix = interpolation_matrix(&spline, &ts);
        let mut controls = solve(matrix, normalized.clone())?;
        if closed {
            for i in 0..degree {
                controls.push(controls[i % count]);
            }
        } else if fit_degree != degree {
            controls = elevate_bezier(controls, degree);
            spline.degree = degree;
            spline.knots = vec![0.0; degree + 1];
            spline.knots.resize(2 * (degree + 1), 1.0);
            spline.weights.resize(degree + 1, 1.0);
        }
        spline.control_points = controls;
        if ts.iter().zip(&normalized).any(|(&t, &point)| {
            let error = distance(spline.point_at(t), point);
            !error.is_finite() || error > 1e-8
        }) {
            return Err(
                "InterpCrv could not resolve a stable spline for these points and settings.".into(),
            );
        }
        for control in &mut spline.control_points {
            *control = origin + *control * scale;
            if !control.is_finite() {
                return Err("InterpCrv exceeded the numeric range.".into());
            }
        }
        if !closed {
            spline.control_points[0] = origin;
            *spline.control_points.last_mut().unwrap() = points[count - 1];
        }
        Ok(Curve::Nurbs(spline))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples() -> [Vec3; 5] {
        [
            Vec3::ZERO,
            Vec3::new(1.0, 2.0, -1.0),
            Vec3::new(3.0, 0.0, 2.0),
            Vec3::new(7.0, 3.0, -2.0),
            Vec3::new(9.0, -1.0, 1.0),
        ]
    }

    #[test]
    fn open_and_periodic_splines_interpolate_uneven_spatial_points() {
        for spacing in [
            KnotSpacing::Uniform,
            KnotSpacing::Chord,
            KnotSpacing::Centripetal,
        ] {
            for closed in [false, true] {
                let points = samples();
                let curve = Curve::interpolate(&points, 3, closed, spacing).unwrap();
                for (t, point) in parameters(&points, closed, spacing)
                    .unwrap()
                    .into_iter()
                    .zip(points)
                {
                    assert!(distance(curve.point_at(t), point) < 1e-10);
                }
                assert_eq!(curve.is_closed(), closed);
                if closed {
                    assert!(curve.tangent_at(0.0).dot(curve.tangent_at(1.0)) > 0.999999);
                }
            }
        }
    }

    #[test]
    fn preserves_requested_degree_with_few_fit_points() {
        let points = samples();
        let curve = Curve::interpolate(&points[..3], 7, false, KnotSpacing::Uniform).unwrap();
        assert!(distance(curve.point_at(0.5), points[1]) < 1e-10);
        let Curve::Nurbs(spline) = curve else {
            panic!("expected NURBS")
        };
        assert_eq!(spline.degree, 7);
        assert_eq!(spline.control_points.len(), 8);
        let curve = Curve::interpolate(&points[..3], 3, true, KnotSpacing::Chord).unwrap();
        assert!(curve.is_closed());
    }

    #[test]
    fn repeated_seam_is_optional_but_consecutive_duplicates_fail() {
        let points = samples();
        let with_seam: Vec<_> = points.into_iter().chain([points[0]]).collect();
        let curve = Curve::interpolate(&points, 3, true, KnotSpacing::Chord).unwrap();
        assert_eq!(
            curve,
            Curve::interpolate(&with_seam, 3, true, KnotSpacing::Chord).unwrap()
        );
        assert!(Curve::interpolate(&[points[0]; 2], 3, false, KnotSpacing::Chord).is_err());
        assert!(Curve::interpolate(&points, 2, true, KnotSpacing::Chord).is_err());
    }
}
