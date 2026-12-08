use crate::{Curve, Mesh, NurbsCurve, Vec3};

const PROFILE_SAMPLES: usize = 768;
const MAX_PROFILE_POINTS: usize = 4096;

impl Curve {
    /// Area and area-weighted centroid of a simple closed planar curve.
    /// Circles, exact ellipses, and straight boundaries use their analytic
    /// geometry. Other curved spans use a bounded sampling of the profile.
    pub fn area_properties(&self) -> Result<(f64, Vec3), String> {
        if !self.is_closed() {
            return Err("Area requires a closed planar curve.".into());
        }
        match self {
            Curve::Circle { plane, radius } => {
                return ellipse_properties(
                    plane.origin,
                    plane.x_axis * *radius,
                    plane.y_axis * *radius,
                );
            }
            Curve::Arc {
                plane,
                radius,
                start_angle,
                end_angle,
            } => {
                if ((end_angle - start_angle).abs() - std::f64::consts::TAU).abs() > 1e-9 {
                    return Err("Area requires a single closed loop.".into());
                }
                return ellipse_properties(
                    plane.origin,
                    plane.x_axis * *radius,
                    plane.y_axis * *radius,
                );
            }
            Curve::Nurbs(curve) => {
                if let Some((center, x, y)) = curve.exact_ellipse_axes() {
                    return ellipse_properties(center, x, y);
                }
            }
            _ => {}
        }
        let points = match self {
            Curve::Polyline { points, .. } => points.clone(),
            Curve::PolyCurve(curve) => curve.tessellate(PROFILE_SAMPLES),
            _ => self.tessellate(PROFILE_SAMPLES),
        };
        polygon_properties(&points)
    }
}

impl Mesh {
    /// Triangle area and area-weighted centroid in world units.
    pub fn area_properties(&self) -> Result<(f64, Vec3), String> {
        let mut total = 0.0;
        let mut centroid = Vec3::ZERO;
        for &[a, b, c] in &self.indices {
            let (Some(&a), Some(&b), Some(&c)) = (
                self.positions.get(a as usize),
                self.positions.get(b as usize),
                self.positions.get(c as usize),
            ) else {
                return Err("AreaCentroid found an invalid mesh vertex index.".into());
            };
            if [a, b, c].iter().any(|point| !point.is_finite()) {
                return Err("AreaCentroid requires finite mesh coordinates.".into());
            }
            let area = (b - a).cross(c - a).length() * 0.5;
            if !area.is_finite() {
                return Err("AreaCentroid exceeded the numeric range.".into());
            }
            if area > 0.0 {
                let face_centroid = a + ((b - a) + (c - a)) / 3.0;
                let next_total = total + area;
                centroid = if total == 0.0 {
                    face_centroid
                } else {
                    centroid + (face_centroid - centroid) * (area / next_total)
                };
                total = next_total;
            }
        }
        check_properties(total, centroid)
    }
}

fn ellipse_properties(center: Vec3, x: Vec3, y: Vec3) -> Result<(f64, Vec3), String> {
    check_properties(std::f64::consts::PI * x.cross(y).length(), center)
}

fn check_properties(area: f64, centroid: Vec3) -> Result<(f64, Vec3), String> {
    if area <= 0.0 || !area.is_finite() || !centroid.is_finite() {
        return Err("Area requires a finite, nondegenerate boundary or mesh.".into());
    }
    Ok((area, centroid))
}

fn polygon_properties(points: &[Vec3]) -> Result<(f64, Vec3), String> {
    if !(3..=MAX_PROFILE_POINTS).contains(&points.len()) {
        return Err(format!(
            "Area needs 3 to {MAX_PROFILE_POINTS} profile points."
        ));
    }
    if points.iter().any(|point| !point.is_finite()) {
        return Err("Area requires finite profile coordinates.".into());
    }
    let origin = points[0];
    let x = points
        .iter()
        .map(|point| *point - origin)
        .max_by(|a, b| a.length_sq().total_cmp(&b.length_sq()))
        .ok_or("Area needs a nonempty profile.")?;
    let scale = x.length();
    if !scale.is_finite() || scale <= 1e-12 {
        return Err("Area requires a nondegenerate profile.".into());
    }
    let x = x / scale;
    let offsets = points.iter().map(|point| (*point - origin) / scale);
    let normal = offsets
        .clone()
        .map(|point| x.cross(point))
        .max_by(|a, b| a.length_sq().total_cmp(&b.length_sq()))
        .unwrap_or(Vec3::ZERO)
        .normalized();
    if normal == Vec3::ZERO {
        return Err("Area requires a nondegenerate profile.".into());
    }
    let y = normal.cross(x);
    let tolerance = (1e-10 / scale).max(1e-8);
    let mut ring = Vec::with_capacity(points.len());
    for point in offsets {
        if point.dot(normal).abs() > tolerance {
            return Err("Area requires a planar profile.".into());
        }
        let xy = [point.dot(x), point.dot(y)];
        if ring.last() != Some(&xy) {
            ring.push(xy);
        }
    }
    if ring.first() == ring.last() {
        ring.pop();
    }
    if ring.len() < 3 || boundary_crosses(&ring) {
        return Err("Area requires a simple profile with no crossing edges.".into());
    }
    let (mut twice_area, mut u, mut v) = (0.0, 0.0, 0.0);
    for (&a, &b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
        let cross = a[0] * b[1] - a[1] * b[0];
        twice_area += cross;
        u += (a[0] + b[0]) * cross;
        v += (a[1] + b[1]) * cross;
    }
    let denominator = 3.0 * twice_area;
    let centroid = origin + (x * (u / denominator) + y * (v / denominator)) * scale;
    check_properties(twice_area.abs() * 0.5 * scale * scale, centroid)
}

pub(crate) fn boundary_crosses(points: &[[f64; 2]]) -> bool {
    let count = points.len();
    let mut edges: Vec<_> = (0..count)
        .map(|i| {
            let a = points[i];
            let b = points[(i + 1) % count];
            (a[0].min(b[0]), a[0].max(b[0]), i, a, b)
        })
        .collect();
    edges.sort_by(|a, b| a.0.total_cmp(&b.0));
    let tolerance = 1e-10;
    for (i, &(_, max_x, first, a, b)) in edges.iter().enumerate() {
        for &(_, _, second, c, d) in edges[i + 1..]
            .iter()
            .take_while(|edge| edge.0 <= max_x + tolerance)
        {
            if first.abs_diff(second) == 1 || first.abs_diff(second) == count - 1 {
                continue;
            }
            if a[1].min(b[1]) > c[1].max(d[1]) + tolerance
                || c[1].min(d[1]) > a[1].max(b[1]) + tolerance
            {
                continue;
            }
            let side = |p: [f64; 2], q: [f64; 2], r: [f64; 2]| {
                (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
            };
            let separates = |left: f64, right: f64| {
                (left > tolerance && right > tolerance) || (left < -tolerance && right < -tolerance)
            };
            if !separates(side(a, b, c), side(a, b, d)) && !separates(side(c, d, a), side(c, d, b))
            {
                return true;
            }
        }
    }
    false
}

impl NurbsCurve {
    /// Return the center and conjugate radius vectors of an exact ellipse
    /// represented by four rational quadratic arcs.
    pub fn exact_ellipse_axes(&self) -> Option<(Vec3, Vec3, Vec3)> {
        let [p0, p1, p2, p3, p4, p5, p6, p7, p8] = self.control_points.as_slice() else {
            return None;
        };
        let knots = self.knots.as_slice();
        let weights = self.weights.as_slice();
        if self.degree != 2 || knots.len() != 12 || weights.len() != 9 {
            return None;
        }
        let interval = knots[11] - knots[0];
        if interval <= 0.0 || !interval.is_finite() {
            return None;
        }
        let expected_knots = [0., 0., 0., 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1., 1., 1.];
        if knots.iter().zip(expected_knots).any(|(knot, unit)| {
            !knot.is_finite() || ((knot - knots[0]) / interval - unit).abs() > 1e-9
        }) || weights[0] <= 0.0
            || weights.iter().enumerate().any(|(i, weight)| {
                let expected = if i % 2 == 0 {
                    1.0
                } else {
                    std::f64::consts::FRAC_1_SQRT_2
                };
                !weight.is_finite() || (weight / weights[0] - expected).abs() > 1e-9
            })
        {
            return None;
        }
        let center = p0.lerp(*p4, 0.5);
        let x = *p0 - center;
        let y = *p2 - center;
        let scale = x.length() + y.length();
        if !scale.is_finite() || x.normalized().cross(y.normalized()).length() < 1e-9 {
            return None;
        }
        let positions = [p1, p3, p5, p6, p7, p8];
        let expected = [x + y, -x + y, -x - y, -y, x - y, x];
        positions
            .iter()
            .zip(expected)
            .all(|(point, offset)| {
                point.is_finite() && (**point - center).distance(offset) <= scale * 1e-8
            })
            .then_some((center, x, y))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Plane;

    #[test]
    fn tilted_ellipse_area_and_centroid_are_analytic() {
        let origin = Vec3::new(3.0, -2.0, 4.0);
        let plane = Plane::from_normal(origin, Vec3::new(1.0, 2.0, 3.0));
        let ellipse = Curve::ellipse(&plane, 5.0, 3.0);
        let (area, centroid) = ellipse.area_properties().unwrap();
        assert!((area - 15.0 * std::f64::consts::PI).abs() < 1e-12);
        assert!(centroid.distance(origin) < 1e-12);
    }

    #[test]
    fn concave_profile_area_and_centroid_are_independent_of_winding() {
        let origin = Vec3::new(1.0e6, -2.0e6, 3.0e6);
        let plane = Plane::from_normal(origin, Vec3::new(0.0, 1.0, 1.0));
        let mut points = [(0., 0.), (2., 0.), (2., 1.), (1., 1.), (1., 2.), (0., 2.)]
            .map(|(x, y)| plane.point_at(x, y));
        for _ in 0..2 {
            let curve = Curve::Polyline {
                points: points.to_vec(),
                closed: true,
            };
            let (area, centroid) = curve.area_properties().unwrap();
            assert!((area - 3.0).abs() < 1e-8);
            assert!(centroid.distance(plane.point_at(5.0 / 6.0, 5.0 / 6.0)) < 1e-8);
            points.reverse();
        }
    }

    #[test]
    fn invalid_boundaries_do_not_return_area_and_mesh_area_weights_each_triangle() {
        let crossing = Curve::Polyline {
            points: vec![
                Vec3::ZERO,
                Vec3::new(4.0, 3.0, 0.0),
                Vec3::Y * 3.0,
                Vec3::X * 3.0,
            ],
            closed: true,
        };
        assert!(crossing.area_properties().is_err());
        let skew = Curve::Polyline {
            points: vec![Vec3::ZERO, Vec3::X, Vec3::new(1.0, 1.0, 0.2), Vec3::Y],
            closed: true,
        };
        assert!(skew.area_properties().is_err());
        let mesh = Mesh {
            positions: vec![
                Vec3::ZERO,
                Vec3::X * 3.0,
                Vec3::Y * 2.0,
                Vec3::Z,
                Vec3::new(1.0, 0.0, 1.0),
                Vec3::new(0.0, 2.0, 1.0),
            ],
            indices: vec![[0, 1, 2], [3, 4, 5]],
            ..Mesh::default()
        };
        let (area, centroid) = mesh.area_properties().unwrap();
        assert_eq!(area, 4.0);
        assert!(centroid.distance(Vec3::new(5.0 / 6.0, 2.0 / 3.0, 0.25)) < 1e-12);
    }
}
