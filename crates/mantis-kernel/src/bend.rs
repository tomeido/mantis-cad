use crate::{
    mesh_deform::{deform_mesh, validate_mesh},
    Mesh, Vec3,
};
use std::f64::consts::PI;

const MAX_BEND_STEP: f64 = PI / 12.0;
const MESH_LIMIT: &str = "Bend exceeds the mesh size limit. Use a longer spine or smaller angle.";

/// Bend straight axial sections around a circular spine. A positive angle
/// bends toward the side reference. The arc preserves the spine length.
pub fn bend_mesh(
    mesh: &Mesh,
    start: Vec3,
    end: Vec3,
    reference: Vec3,
    angle: f64,
) -> Result<Mesh, String> {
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
    if angle == 0.0 {
        validate_mesh(mesh, "Bend", MESH_LIMIT)?;
        return Ok(mesh.clone());
    }
    let binormal = axis.cross(normal);
    deform_mesh(
        mesh,
        "Bend",
        MESH_LIMIT,
        |point| {
            let relative = point - start;
            let phase = angle * (relative.dot(axis) / length);
            let scale = 1.0 - angle * (relative.dot(normal) / length);
            if !scale.is_finite() || scale <= 0.0 {
                return Err("Bend would collapse or reverse a cross section. Extend the spine or reduce the angle.".into());
            }
            if !phase.is_finite() {
                return Err("Bend exceeds the supported angle range.".into());
            }
            Ok(phase)
        },
        |_, _, from, to| (from - to).abs() > MAX_BEND_STEP,
        |point, phase| {
            let relative = point - start;
            let axial = relative.dot(axis);
            let offset = relative.dot(normal);
            let (sin, cos) = phase.sin_cos();
            let half = phase * 0.5;
            // Using sinc and the half-angle formula keeps nearly straight bends stable.
            let spine_axial = axial * sinc(phase);
            let spine_radial = axial * sinc(half) * half.sin();
            start
                + axis * (spine_axial - offset * sin)
                + normal * (spine_radial + offset * cos)
                + binormal * relative.dot(binormal)
        },
    )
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
