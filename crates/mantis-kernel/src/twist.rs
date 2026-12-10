use crate::curve_deform::{deform_curve_polyline, in_section};
use crate::mesh_deform::{deform_mesh, validate_mesh};
use crate::{Curve, Mat4, Mesh, Vec3};
use std::f64::consts::PI;

const MAX_TWIST_STEP: f64 = PI / 12.0;
const MESH_LIMIT: &str = "Twist exceeds the mesh size limit. Use a longer axis or smaller angle.";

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
        in_section(
            curve,
            &|point| (self.rotation(point) - rotation).abs() <= 1e-12,
            &|axis, radius| {
                (self.angle * axis.dot(self.direction) * radius / self.length).abs() <= 1e-12
            },
        )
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
    deform_curve_polyline(
        curve,
        "Twist",
        MAX_TWIST_STEP,
        |point| Ok(axis.rotation(point)),
        |point, rotation| Ok(axis.rotate(point, rotation)),
    )
}

/// Twist a mesh around a straight axis, applying `angle` at `start` and zero
/// at `end`. The rotation changes linearly along the complete axis.
pub fn twist_mesh(mesh: &Mesh, start: Vec3, end: Vec3, angle: f64) -> Result<Mesh, String> {
    let axis = TwistAxis::new(start, end, angle)?;
    if angle == 0.0 {
        validate_mesh(mesh, "Twist", MESH_LIMIT)?;
        return Ok(mesh.clone());
    }
    deform_mesh(
        mesh,
        "Twist",
        MESH_LIMIT,
        |point| {
            let rotation = axis.rotation(point);
            if rotation.is_finite() {
                Ok(rotation)
            } else {
                Err("Twist exceeds the supported angle range.".into())
            }
        },
        |_, _, from, to| (from - to).abs() > MAX_TWIST_STEP,
        |point, rotation| Ok(axis.rotate(point, rotation)),
    )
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
