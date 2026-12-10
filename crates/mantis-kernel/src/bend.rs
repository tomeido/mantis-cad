use crate::{
    curve_deform::{deform_curve_polyline, in_section},
    mesh_deform::{deform_mesh, validate_mesh},
    Curve, Mat4, Mesh, Plane, Vec3,
};
use std::f64::consts::{PI, TAU};

const MAX_BEND_STEP: f64 = PI / 12.0;
const MESH_LIMIT: &str = "Bend exceeds the mesh size limit. Use a longer spine or smaller angle.";
const LINE_LIMIT: usize = 8192;

struct BendSpine {
    start: Vec3,
    axis: Vec3,
    normal: Vec3,
    binormal: Vec3,
    length: f64,
    angle: f64,
}

impl BendSpine {
    fn new(start: Vec3, end: Vec3, reference: Vec3, angle: f64) -> Result<Self, String> {
        let delta = end - start;
        let length = delta.length();
        let axis = delta.normalized();
        if !start.is_finite() || !end.is_finite() || !length.is_finite() || axis == Vec3::ZERO {
            return Err("Bend needs two distinct, finite spine points.".into());
        }
        let radial = reference - start;
        let normal = (radial - axis * radial.dot(axis)).normalized();
        if !reference.is_finite() || !normal.is_finite() || normal == Vec3::ZERO {
            return Err("Bend needs a finite side reference off the spine.".into());
        }
        if !angle.is_finite() {
            return Err("Bend needs a finite angle.".into());
        }
        Ok(Self {
            start,
            axis,
            normal,
            binormal: axis.cross(normal),
            length,
            angle,
        })
    }

    fn phase(&self, point: Vec3) -> Result<f64, String> {
        let relative = point - self.start;
        let phase = self.angle * (relative.dot(self.axis) / self.length);
        let scale = 1.0 - self.angle * (relative.dot(self.normal) / self.length);
        if !scale.is_finite() || scale <= 0.0 {
            return Err("Bend would collapse or reverse a cross section. Extend the spine or reduce the angle.".into());
        }
        if !phase.is_finite() {
            return Err("Bend exceeds the supported angle range.".into());
        }
        Ok(phase)
    }

    fn point(&self, point: Vec3, phase: f64) -> Vec3 {
        let relative = point - self.start;
        let axial = relative.dot(self.axis);
        let offset = relative.dot(self.normal);
        let (sin, cos) = phase.sin_cos();
        let half = phase * 0.5;
        // The half-angle form keeps nearly straight bends stable.
        let spine_axial = axial * sinc(phase);
        let spine_radial = axial * sinc(half) * half.sin();
        self.start
            + self.axis * (spine_axial - offset * sin)
            + self.normal * (spine_radial + offset * cos)
            + self.binormal * relative.dot(self.binormal)
    }

    fn axial_arc(&self, a: Vec3, b: Vec3, first: f64, last: f64) -> Option<Curve> {
        let sweep = last - first;
        let chord = b - a;
        let tolerance = 1e-9 * chord.length().max(1.0);
        let transverse = chord - self.axis * chord.dot(self.axis);
        if transverse.length() > tolerance || sweep.abs() >= TAU {
            return None;
        }
        let relative = a - self.start;
        let radius = self.length / self.angle;
        let offset = radius - relative.dot(self.normal);
        let origin =
            self.start + self.normal * radius + self.binormal * relative.dot(self.binormal);
        if !origin.is_finite() || !offset.is_finite() || offset == 0.0 {
            return None;
        }
        let (sin, cos) = first.sin_cos();
        let sign = offset.signum();
        let arc = Curve::Arc {
            plane: Plane {
                origin,
                x_axis: (self.axis * sin - self.normal * cos) * sign,
                y_axis: (self.axis * cos + self.normal * sin) * sign,
            },
            radius: offset.abs(),
            start_angle: 0.0,
            end_angle: sweep,
        };
        // A very large radius can lose endpoint precision in the arc representation.
        (arc.point_at(0.0).distance(self.point(a, first)) <= tolerance
            && arc.point_at(1.0).distance(self.point(b, last)) <= tolerance)
            .then_some(arc)
    }
}

/// Bend straight axial sections around a circular spine. A positive angle
/// bends toward the side reference. The arc preserves the spine length.
pub fn bend_mesh(
    mesh: &Mesh,
    start: Vec3,
    end: Vec3,
    reference: Vec3,
    angle: f64,
) -> Result<Mesh, String> {
    let spine = BendSpine::new(start, end, reference, angle)?;
    if angle == 0.0 {
        validate_mesh(mesh, "Bend", MESH_LIMIT)?;
        return Ok(mesh.clone());
    }
    deform_mesh(
        mesh,
        "Bend",
        MESH_LIMIT,
        |point| spine.phase(point),
        |_, _, from, to| (from - to).abs() > MAX_BEND_STEP,
        |point, phase| Ok(spine.point(point, phase)),
    )
}

/// Bend a straight line, keeping an exact line in a cross section and an exact
/// circular arc along the spine when it fits the arc representation.
pub fn bend_line(
    a: Vec3,
    b: Vec3,
    start: Vec3,
    end: Vec3,
    reference: Vec3,
    angle: f64,
) -> Result<Curve, String> {
    let spine = BendSpine::new(start, end, reference, angle)?;
    if !a.is_finite() || !b.is_finite() || a == b {
        return Err("Bend needs a line with two distinct, finite endpoints.".into());
    }
    let first = spine.phase(a)?;
    let last = spine.phase(b)?;
    if angle == 0.0 {
        return Ok(Curve::Line { a, b });
    }
    if (last - first).abs() <= 1e-12 {
        return Ok(Curve::Line {
            a: spine.point(a, first),
            b: spine.point(b, last),
        });
    }
    if let Some(arc) = spine.axial_arc(a, b, first, last) {
        return Ok(arc);
    }
    let segments = ((last - first).abs() / MAX_BEND_STEP).ceil().max(2.0);
    if !segments.is_finite() || segments > LINE_LIMIT as f64 {
        return Err(
            "Bend exceeds the line sampling limit. Use a longer spine or smaller angle.".into(),
        );
    }
    let points: Vec<_> = (0..=segments as usize)
        .map(|index| {
            let t = index as f64 / segments;
            spine.point(a.lerp(b, t), first * (1.0 - t) + last * t)
        })
        .collect();
    if points.iter().any(|point| !point.is_finite()) {
        return Err("Bend exceeds the supported coordinate range.".into());
    }
    Ok(Curve::Polyline {
        points,
        closed: false,
    })
}

/// Bend an editable curve around the spine, preserving rigid cross-section profiles.
pub fn bend_curve(
    curve: &Curve,
    start: Vec3,
    end: Vec3,
    reference: Vec3,
    angle: f64,
) -> Result<Curve, String> {
    if let Curve::Line { a, b } = curve {
        return bend_line(*a, *b, start, end, reference, angle);
    }
    let spine = BendSpine::new(start, end, reference, angle)?;
    if angle == 0.0 {
        return Ok(curve.clone());
    }
    let sampled = deform_curve_polyline(
        curve,
        "Bend",
        MAX_BEND_STEP,
        |point| spine.phase(point),
        |point, phase| Ok(spine.point(point, phase)),
    )?;
    let first = curve.point_at(0.0);
    let relative = first - start;
    let anchor = start + spine.axis * relative.dot(spine.axis);
    if !in_section(
        curve,
        &|point| (angle * (point - anchor).dot(spine.axis) / spine.length).abs() <= 1e-12,
        &|axis, radius| (angle * axis.dot(spine.axis) * radius / spine.length).abs() <= 1e-12,
    ) {
        return Ok(sampled);
    }
    let phase = spine.phase(first)?;
    let offset = spine.point(anchor, phase) - anchor;
    let transform = Mat4::translation(offset) * Mat4::rotation_axis(anchor, spine.binormal, phase);
    Ok(curve.transformed(&transform))
}

fn sinc(angle: f64) -> f64 {
    if angle == 0.0 {
        1.0
    } else {
        angle.sin() / angle
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{solid::check_mesh_topology, Plane};

    #[test]
    fn bend_rotates_a_cross_section_circle_as_an_analytic_circle() {
        let start = Vec3::ZERO;
        let end = Vec3::Z * 4.0;
        let source = Curve::Circle {
            plane: Plane::world_xy_at(Vec3::Z * 2.0),
            radius: 0.25,
        };
        let bent = bend_curve(&source, start, end, Vec3::X, PI / 2.0).unwrap();
        let Curve::Circle { plane, radius } = bent else {
            panic!("a cross-section circle should stay circular");
        };
        let spine_radius = 8.0 / PI;
        let fraction = std::f64::consts::FRAC_1_SQRT_2;
        let center = Vec3::new(
            spine_radius * (1.0 - fraction),
            0.0,
            spine_radius * fraction,
        );
        assert!(plane.origin.distance(center) < 1e-9);
        assert!(plane.normal().distance(Vec3::new(fraction, 0.0, fraction)) < 1e-9);
        assert!((radius - 0.25).abs() < 1e-9);
    }

    #[test]
    fn bend_samples_a_curve_that_crosses_sections_and_preserves_closure() {
        let start = Vec3::ZERO;
        let end = Vec3::Z * 4.0;
        let source = Curve::Circle {
            plane: Plane {
                origin: Vec3::Z * 2.0,
                x_axis: Vec3::Z,
                y_axis: Vec3::Y,
            },
            radius: 0.5,
        };
        let spine = BendSpine::new(start, end, Vec3::X, PI / 2.0).unwrap();
        let bent = bend_curve(&source, start, end, Vec3::X, PI / 2.0).unwrap();
        let Curve::Polyline { points, closed } = bent else {
            panic!("a curve that crosses sections should be sampled");
        };
        assert!(closed && points.len() >= 128);
        for t in [0.0, 0.25, 0.5, 0.75] {
            let point = source.point_at(t);
            let expected = spine.point(point, spine.phase(point).unwrap());
            assert!(points.iter().any(|actual| actual.distance(expected) < 1e-9));
        }
        assert!(points[0].distance(*points.last().unwrap()) > 1e-9);
    }

    #[test]
    fn bends_axial_lines_into_exact_arcs_with_the_correct_direction() {
        let start = Vec3::ZERO;
        let end = Vec3::Z * 4.0;
        let length = 4.0;
        for angle in [PI / 2.0, -PI / 2.0] {
            let radius = length / angle;
            let curve = bend_line(start, end, start, end, Vec3::X, angle).unwrap();
            let Curve::Arc {
                plane,
                radius: actual_radius,
                end_angle,
                ..
            } = &curve
            else {
                panic!("expected an exact arc for the spine line");
            };
            assert!(plane.origin.distance(Vec3::X * radius) < 1e-9);
            assert!((actual_radius - radius.abs()).abs() < 1e-9);
            assert!((end_angle - angle).abs() < 1e-9);
            assert!((curve.length() - length).abs() < 1e-9);
            assert!(curve.point_at(0.0).distance(start) < 1e-9);
            assert!(
                curve
                    .point_at(1.0)
                    .distance(Vec3::new(radius, 0.0, radius.abs()))
                    < 1e-9
            );
        }
    }

    #[test]
    fn bend_keeps_transverse_lines_and_samples_oblique_lines() {
        let start = Vec3::ZERO;
        let end = Vec3::Z * 4.0;
        let side = Vec3::X;
        let angle = PI / 2.0;
        let transverse = bend_line(
            Vec3::Z * 2.0,
            Vec3::Z * 2.0 + Vec3::Y,
            start,
            end,
            side,
            angle,
        )
        .unwrap();
        let Curve::Line { a, b } = transverse else {
            panic!("expected a rigid transverse line");
        };
        let radius = 8.0 / PI;
        let fraction = std::f64::consts::FRAC_1_SQRT_2;
        let middle = Vec3::new(radius * (1.0 - fraction), 0.0, radius * fraction);
        assert!(a.distance(middle) < 1e-9 && b.distance(middle + Vec3::Y) < 1e-9);
        let oblique = bend_line(start, end + Vec3::Y, start, end, side, angle).unwrap();
        let Curve::Polyline { points, closed } = oblique else {
            panic!("expected a sampled oblique line");
        };
        assert!(!closed);
        assert!(points
            .iter()
            .any(|point| point.distance(middle + Vec3::Y * 0.5) < 1e-9));
    }

    #[test]
    fn bend_maps_the_spine_to_a_circular_arc_and_preserves_closed_topology() {
        let source = Mesh::box_mesh(&Plane::world_xy(), 1.0, 1.0, 4.0);
        let bent = bend_mesh(&source, Vec3::ZERO, Vec3::Z * 4.0, Vec3::X, PI / 2.0).unwrap();
        let radius = 8.0 / PI;
        let fraction = std::f64::consts::FRAC_1_SQRT_2;
        for point in [
            Vec3::ZERO,
            Vec3::new(radius * (1.0 - fraction), 0.0, radius * fraction),
            Vec3::new(radius, 0.0, radius),
            Vec3::new(radius, 1.0, radius - 1.0),
        ] {
            assert!(bent
                .positions
                .iter()
                .any(|candidate| candidate.distance(point) < 1e-9));
        }
        let topology = check_mesh_topology(&bent, 1e-7).unwrap();
        assert!(!topology.has_integrity_issues(), "{topology:?}");
        assert_eq!(topology.boundary_edges, 0);
        assert!((bent.volume() - 4.0 * (1.0 - 0.5 / radius)).abs() < 0.1);
    }

    #[test]
    fn bend_handles_nearly_straight_angles_and_rejects_a_folded_section() {
        let source = Mesh::box_mesh(&Plane::world_xy(), 1.0, 1.0, 4.0);
        let near = bend_mesh(&source, Vec3::ZERO, Vec3::Z * 4.0, Vec3::X, 1e-14).unwrap();
        assert!(near
            .positions
            .iter()
            .zip(&source.positions)
            .all(|(a, b)| a.distance(*b) < 1e-12));
        assert_eq!(
            bend_mesh(&source, Vec3::ZERO, Vec3::Z, Vec3::X, 0.0).unwrap(),
            source
        );
        assert!(bend_mesh(&source, Vec3::ZERO, Vec3::Z, Vec3::X, PI / 2.0).is_err());
        assert!(bend_mesh(&source, Vec3::ZERO, Vec3::Z, Vec3::Z, 1.0).is_err());
    }
}
