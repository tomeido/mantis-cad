use crate::{Curve, Mat4, Mesh, Vec3};
use std::collections::BTreeMap;
use std::f64::consts::PI;

const MAX_TWIST_STEP: f64 = PI / 12.0;
const MAX_VERTICES: usize = 500_000;
const MAX_FACES: usize = 1_000_000;
const MAX_CURVE_POINTS: usize = 65_536;
const MESH_LIMIT: &str = "Twist exceeds the mesh size limit. Use a longer axis or smaller angle.";
const CURVE_LIMIT: &str =
    "Twist exceeds the curve sampling limit. Use a longer axis or smaller angle.";

struct TwistAxis {
    start: Vec3,
    direction: Vec3,
    length: f64,
    angle: f64,
}

impl TwistAxis {
    fn new(start: Vec3, end: Vec3, angle: f64) -> Result<Self, String> {
        let delta = end - start;
        let length = delta.length();
        let direction = delta.normalized();
        if !start.is_finite() || !end.is_finite() || !length.is_finite() || direction == Vec3::ZERO
        {
            return Err("Twist needs two distinct, finite axis points.".into());
        }
        if !angle.is_finite() {
            return Err("Twist needs a finite angle.".into());
        }
        Ok(Self {
            start,
            direction,
            length,
            angle,
        })
    }

    fn rotation(&self, point: Vec3) -> f64 {
        self.angle * (1.0 - (point - self.start).dot(self.direction) / self.length)
    }

    fn rotate(&self, point: Vec3, rotation: f64) -> Vec3 {
        let relative = point - self.start;
        let along = self.direction * relative.dot(self.direction);
        let radial = relative - along;
        let (sin, cos) = rotation.sin_cos();
        self.start + along + radial * cos + self.direction.cross(radial) * sin
    }

    fn has_constant_rotation(&self, curve: &Curve, rotation: f64) -> bool {
        let same = |point| (self.rotation(point) - rotation).abs() <= 1e-12;
        match curve {
            Curve::Line { a, b } => same(*a) && same(*b),
            Curve::Polyline { points, .. } => points.iter().copied().all(same),
            Curve::Circle { plane, radius } | Curve::Arc { plane, radius, .. } => {
                same(plane.origin)
                    && [plane.x_axis, plane.y_axis].iter().all(|axis| {
                        (self.angle * axis.dot(self.direction) * radius / self.length).abs()
                            <= 1e-12
                    })
            }
            Curve::Nurbs(spline) => spline.control_points.iter().copied().all(same),
            Curve::PolyCurve(curve) => curve
                .segments()
                .iter()
                .all(|segment| self.has_constant_rotation(segment, rotation)),
        }
    }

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
        let span = (self.rotation(point_at(1.0)) - self.rotation(point_at(0.0))).abs();
        let count = (span / MAX_TWIST_STEP).ceil().max(1.0);
        if !span.is_finite() || count >= (MAX_CURVE_POINTS - output.len()) as f64 {
            return Err(CURVE_LIMIT.into());
        }
        let count = count as usize;
        for i in 0..count {
            let point = point_at(i as f64 / count as f64);
            output.push(self.rotate(point, self.rotation(point)));
        }
        Ok(())
    }
}

/// Twist a curve around a straight axis. Cross sections of the axis retain
/// their curve types. Curves that span several sections are sampled in order.
pub fn twist_curve(curve: &Curve, start: Vec3, end: Vec3, angle: f64) -> Result<Curve, String> {
    let axis = TwistAxis::new(start, end, angle)?;
    if angle == 0.0 {
        return Ok(curve.clone());
    }
    let rotation = axis.rotation(curve.point_at(0.0));
    if rotation.is_finite() && axis.has_constant_rotation(curve, rotation) {
        return Ok(curve.transformed(&Mat4::rotation_axis(start, axis.direction, rotation)));
    }
    let closed = curve.is_closed();
    let mut points = Vec::new();
    axis.sample_curve(curve, &mut points)?;
    if !closed {
        let end = curve.point_at(1.0);
        points.push(axis.rotate(end, axis.rotation(end)));
    }
    if points.len() < 2 || points.iter().any(|point| !point.is_finite()) {
        return Err("Twist needs a curve with finite points.".into());
    }
    Ok(Curve::Polyline { points, closed })
}

/// Twist a mesh around a straight axis, applying `angle` at `start` and zero
/// at `end`. The rotation changes linearly along the complete axis.
pub fn twist_mesh(mesh: &Mesh, start: Vec3, end: Vec3, angle: f64) -> Result<Mesh, String> {
    let axis = TwistAxis::new(start, end, angle)?;
    if mesh.positions.len() > MAX_VERTICES || mesh.indices.len() > MAX_FACES {
        return Err(MESH_LIMIT.into());
    }
    if mesh.positions.iter().any(|pos| !pos.is_finite())
        || mesh
            .indices
            .iter()
            .flatten()
            .any(|index| *index as usize >= mesh.positions.len())
    {
        return Err("Twist needs a mesh with finite vertices and valid faces.".into());
    }
    if angle == 0.0 {
        return Ok(mesh.clone());
    }
    let mut positions = mesh.positions.clone();
    let mut rotations: Vec<_> = positions
        .iter()
        .map(|position| axis.rotation(*position))
        .collect();
    if rotations.iter().any(|rotation| !rotation.is_finite()) {
        return Err("Twist exceeds the supported angle range.".into());
    }
    let mut indices = mesh.indices.clone();
    for _ in 0..32 {
        let mut midpoints = BTreeMap::new();
        let mut faces = Vec::with_capacity(indices.len());
        for [a, b, c] in indices {
            let mut mids = [None; 3];
            for (slot, (left, right)) in mids.iter_mut().zip([(a, b), (b, c), (c, a)]) {
                let from = rotations[left as usize];
                let to = rotations[right as usize];
                if (from - to).abs() > MAX_TWIST_STEP {
                    let key = (left.min(right), left.max(right));
                    let midpoint = if let Some(&index) = midpoints.get(&key) {
                        index
                    } else {
                        if positions.len() == MAX_VERTICES {
                            return Err(MESH_LIMIT.into());
                        }
                        let index = positions.len() as u32;
                        positions
                            .push((positions[left as usize] + positions[right as usize]) * 0.5);
                        rotations.push(from * 0.5 + to * 0.5);
                        midpoints.insert(key, index);
                        index
                    };
                    *slot = Some(midpoint);
                }
            }
            split_triangle([a, b, c], mids, &mut faces);
            if faces.len() > MAX_FACES {
                return Err(MESH_LIMIT.into());
            }
        }
        if midpoints.is_empty() {
            for (point, rotation) in positions.iter_mut().zip(rotations) {
                *point = axis.rotate(*point, rotation);
            }
            if positions.iter().any(|position| !position.is_finite()) {
                return Err("Twist exceeds the supported coordinate range.".into());
            }
            let mut result = Mesh {
                positions,
                indices: faces,
                normals: Vec::new(),
            };
            result.recompute_normals();
            return Ok(result);
        }
        indices = faces;
    }
    Err(MESH_LIMIT.into())
}

fn split_triangle(mut vertices: [u32; 3], mut mids: [Option<u32>; 3], faces: &mut Vec<[u32; 3]>) {
    match mids {
        [None, None, None] => faces.push(vertices),
        [Some(ab), Some(bc), Some(ca)] => {
            let [a, b, c] = vertices;
            faces.extend([[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]);
        }
        _ => {
            // Rotate the indices cyclically so the subdivided edges are first.
            let rotation = if mids.iter().flatten().count() == 1 {
                mids.iter().position(Option::is_some).unwrap()
            } else {
                (mids.iter().position(Option::is_none).unwrap() + 1) % 3
            };
            vertices.rotate_left(rotation);
            mids.rotate_left(rotation);
            let [a, b, c] = vertices;
            let ab = mids[0].unwrap();
            if let Some(bc) = mids[1] {
                faces.extend([[a, ab, bc], [ab, b, bc], [a, bc, c]]);
            } else {
                faces.extend([[a, ab, c], [ab, b, c]]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{solid::check_mesh_topology, Plane};

    #[test]
    fn twist_preserves_analytic_profiles_at_a_constant_axis_height() {
        let curve = Curve::Circle {
            plane: Plane::world_xy_at(Vec3::new(2.0, 0.0, 2.0)),
            radius: 0.5,
        };
        let twisted = twist_curve(&curve, Vec3::ZERO, Vec3::Z * 4.0, PI / 2.0).unwrap();
        let Curve::Circle { plane, radius } = twisted else {
            panic!("a cross-section should stay circular");
        };
        let sqrt_two = 2.0_f64.sqrt();
        assert!(plane.origin.distance(Vec3::new(sqrt_two, sqrt_two, 2.0)) < 1e-9);
        assert!((radius - 0.5).abs() < 1e-9);
    }

    #[test]
    fn twist_samples_variable_sections_and_retains_polyline_corners_and_closure() {
        let origin = Vec3::ZERO;
        let end = Vec3::Z * 4.0;
        let line = Curve::Line {
            a: Vec3::X,
            b: Vec3::new(1.0, 0.0, 4.0),
        };
        let twisted = twist_curve(&line, origin, end, PI / 2.0).unwrap();
        let Curve::Polyline { points, closed } = twisted else {
            panic!("a line along the axis range should be sampled");
        };
        assert!(!closed);
        assert!(points[0].distance(Vec3::Y) < 1e-9);
        assert!(points.last().unwrap().distance(Vec3::new(1.0, 0.0, 4.0)) < 1e-9);
        let fraction = std::f64::consts::FRAC_1_SQRT_2;
        assert!(points
            .iter()
            .any(|point| point.distance(Vec3::new(fraction, fraction, 2.0)) < 1e-9));

        let source = Curve::Polyline {
            points: vec![Vec3::X, Vec3::new(2.0, 0.0, 2.0), Vec3::new(1.0, 0.0, 4.0)],
            closed: true,
        };
        let twisted = twist_curve(&source, origin, end, PI / 2.0).unwrap();
        let Curve::Polyline { points, closed } = twisted else {
            panic!("expected a twisted polygon");
        };
        assert!(closed);
        assert!(points[0].distance(*points.last().unwrap()) > 1e-9);
        assert!(points.iter().any(|point| point.distance(Vec3::new(
            2.0 * fraction,
            2.0 * fraction,
            2.0
        )) < 1e-9));
    }

    #[test]
    fn twist_rotates_sections_and_refines_a_closed_mesh_without_opening_seams() {
        let plane = Plane::world_xy_at(Vec3::X);
        let box_mesh = Mesh::box_mesh(&plane, 1.0, 0.5, 4.0);
        let transformed = twist_mesh(&box_mesh, Vec3::ZERO, Vec3::Z * 4.0, PI / 2.0).unwrap();
        let mid = std::f64::consts::FRAC_1_SQRT_2;
        for point in [Vec3::Y, Vec3::new(mid, mid, 2.0), Vec3::new(1.0, 0.0, 4.0)] {
            assert!(transformed
                .positions
                .iter()
                .any(|candidate| candidate.distance(point) < 1e-9));
        }
        assert!(transformed.triangle_count() > box_mesh.triangle_count());
        let topology = check_mesh_topology(&transformed, 1e-7).unwrap();
        assert_eq!(topology.boundary_edges, 0, "{topology:?}");
        assert!(!topology.has_integrity_issues(), "{topology:?}");
        assert!(transformed.volume() > 0.0);
    }

    #[test]
    fn twist_leaves_zero_rotation_exact_and_rejects_invalid_axes_and_faces() {
        let mesh = Mesh::box_mesh(&Plane::world_xy(), 2.0, 3.0, 4.0);
        assert_eq!(twist_mesh(&mesh, Vec3::ZERO, Vec3::Z, 0.0).unwrap(), mesh);
        assert!(twist_mesh(&mesh, Vec3::Z, Vec3::Z, 1.0).is_err());
        assert!(twist_mesh(&mesh, Vec3::ZERO, Vec3::Z, f64::NAN).is_err());
        let mut invalid = mesh;
        invalid.indices[0][0] = u32::MAX;
        assert!(twist_mesh(&invalid, Vec3::ZERO, Vec3::Z, 1.0).is_err());
    }
}
