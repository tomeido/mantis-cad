use crate::{
    mesh_deform::{deform_mesh, validate_mesh},
    Mesh, Vec3,
};

const MESH_LIMIT: &str =
    "Taper exceeds the mesh size limit. Use a longer axis or smaller scale change.";

/// Keep axial positions fixed while changing the scale of the cross section
/// linearly from 1 at `start` to `end_radius / start_radius` at `end`.
pub fn taper_mesh(
    mesh: &Mesh,
    start: Vec3,
    end: Vec3,
    start_radius: f64,
    end_radius: f64,
) -> Result<Mesh, String> {
    let delta = end - start;
    let length = delta.length();
    let axis = delta.normalized();
    if !start.is_finite() || !end.is_finite() || !length.is_finite() || axis == Vec3::ZERO {
        return Err("Taper needs two distinct, finite axis points.".into());
    }
    if !start_radius.is_finite()
        || !end_radius.is_finite()
        || start_radius <= 0.0
        || end_radius <= 0.0
    {
        return Err("Taper needs finite, positive start and end distances.".into());
    }
    let ratio = end_radius / start_radius;
    if !ratio.is_finite() || ratio <= 0.0 {
        return Err("Taper needs a finite, positive ratio of end to start distance.".into());
    }
    if ratio == 1.0 {
        validate_mesh(mesh, "Taper", MESH_LIMIT)?;
        return Ok(mesh.clone());
    }
    let tolerance = (mesh.bbox().diagonal() * 1e-3).max(1e-9);
    deform_mesh(
        mesh,
        "Taper",
        MESH_LIMIT,
        |point| {
            let station = (point - start).dot(axis) / length;
            let scale = ratio.mul_add(station, 1.0 - station);
            if scale.is_finite() && scale > 0.0 {
                Ok(scale)
            } else {
                Err("Taper would collapse or reverse a cross section. Extend the axis or adjust the distances.".into())
            }
        },
        |a, b, from, to| {
            let edge = b - a;
            let radial = edge - axis * edge.dot(axis);
            // The taper scale and radial position both vary linearly along an edge.
            (to - from).abs() * radial.length() * 0.25 > tolerance
        },
        |point, scale| {
            let relative = point - start;
            let along = axis * relative.dot(axis);
            start + along + (relative - along) * scale
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{solid::check_mesh_topology, Plane};

    #[test]
    fn taper_scales_cross_sections_and_keeps_a_closed_frustum() {
        let source = Mesh::box_mesh(&Plane::world_xy(), 2.0, 2.0, 4.0);
        let mesh = taper_mesh(&source, Vec3::ZERO, Vec3::Z * 4.0, 2.0, 1.0).unwrap();
        for point in [
            Vec3::new(2.0, 2.0, 0.0),
            Vec3::new(0.75, 0.0, 2.0),
            Vec3::new(1.0, 1.0, 4.0),
        ] {
            assert!(mesh
                .positions
                .iter()
                .any(|candidate| candidate.distance(point) < 1e-9));
        }
        assert!((mesh.volume() - 28.0 / 3.0).abs() < 1e-8);
        let topology = check_mesh_topology(&mesh, 1e-7).unwrap();
        assert_eq!(topology.boundary_edges, 0);
        assert!(!topology.has_integrity_issues(), "{topology:?}");
    }

    #[test]
    fn taper_rejects_an_inverted_section_and_preserves_equal_radius_input() {
        let mesh = Mesh::box_mesh(&Plane::world_xy(), 2.0, 2.0, 4.0);
        assert_eq!(
            taper_mesh(&mesh, Vec3::ZERO, Vec3::Z, 1.0, 1.0).unwrap(),
            mesh
        );
        assert!(taper_mesh(&mesh, Vec3::ZERO, Vec3::Z, 1.0, 0.5).is_err());
        assert!(taper_mesh(&mesh, Vec3::Z, Vec3::Z, 1.0, 2.0).is_err());
        assert!(taper_mesh(&mesh, Vec3::ZERO, Vec3::Z, 0.0, 2.0).is_err());
    }
}
