//! Signed offsets along welded mesh vertex normals.

use super::{
    check_self_intersections, check_shell_winding, check_topology, reverse_boundary_edges,
    tolerance_valid, welded_mesh, Budget, MAX_SOLID_TRIANGLES,
};
use crate::{Mesh, Vec3};

fn face_normal(points: &[Vec3], triangle: [u32; 3]) -> Vec3 {
    let [a, b, c] = triangle.map(|index| points[index as usize]);
    (b - a).cross(c - a)
}

// Angle weights give a tessellated corner the same normal regardless of how
// its planar faces were split into triangles.
fn vertex_normals(mesh: &Mesh) -> Result<Vec<Vec3>, String> {
    let mut normals = vec![Vec3::ZERO; mesh.positions.len()];
    for &triangle in &mesh.indices {
        let face = face_normal(&mesh.positions, triangle);
        let unit = face / face.length();
        for i in 0..3 {
            let vertex = triangle[i] as usize;
            let a = mesh.positions[triangle[(i + 1) % 3] as usize] - mesh.positions[vertex];
            let b = mesh.positions[triangle[(i + 2) % 3] as usize] - mesh.positions[vertex];
            let angle = a.cross(b).length().atan2(a.dot(b));
            normals[vertex] = normals[vertex] + unit * angle;
        }
    }
    for normal in &mut normals {
        *normal = normal.normalized();
        if *normal == Vec3::ZERO {
            return Err("OffsetMesh cannot determine a vertex normal.".into());
        }
    }
    Ok(normals)
}

/// Extrude a planar indexed surface along its normal, sealing every boundary loop.
pub fn extrude_planar_mesh(mesh: &Mesh, direction: Vec3) -> Result<Mesh, String> {
    let Some(&[i, j, k]) = mesh.indices.first() else {
        return Err("Planar mesh extrusion needs at least one face.".into());
    };
    let (Some(a), Some(b), Some(c)) = (
        mesh.positions.get(i as usize),
        mesh.positions.get(j as usize),
        mesh.positions.get(k as usize),
    ) else {
        return Err("Planar mesh extrusion has an invalid face index.".into());
    };
    let normal = (*b - *a).cross(*c - *a).normalized();
    let length = direction.length();
    if !length.is_finite() || length <= 1e-9 || direction.cross(normal).length() > 1e-8 * length {
        return Err(
            "Planar mesh extrusion needs a finite direction perpendicular to its surface.".into(),
        );
    }
    if normal == Vec3::ZERO || !crate::ops::points_are_planar(&mesh.positions) {
        return Err("Planar mesh extrusion needs a nondegenerate planar surface.".into());
    }
    let tolerance = (length.min(mesh.bbox().diagonal()) * 1e-7).clamp(1e-12, 1e-6);
    offset_mesh(mesh, direction.dot(normal), true, tolerance)
}

/// Move welded vertices along their normals by a signed distance. With
/// `solid`, join both skins with side walls along the open mesh boundaries.
pub fn offset_mesh(
    mesh: &Mesh,
    distance: f64,
    solid: bool,
    tolerance: f64,
) -> Result<Mesh, String> {
    tolerance_valid(tolerance)?;
    if !distance.is_finite() || distance.abs() <= tolerance {
        return Err("OffsetMesh distance must be finite and larger than the tolerance.".into());
    }
    let source = welded_mesh(mesh, tolerance, false, MAX_SOLID_TRIANGLES)?;
    let boundary = reverse_boundary_edges(&source.indices, "OffsetMesh")?;
    if solid && boundary.is_empty() {
        return Err("OffsetMesh needs an open mesh boundary to build a solid.".into());
    }
    let normals = vertex_normals(&source)?;
    let mut result = Mesh {
        positions: source
            .positions
            .iter()
            .zip(normals)
            .map(|(&position, normal)| position + normal * distance)
            .collect(),
        indices: source.indices.clone(),
        normals: Vec::new(),
    };
    if source.indices.iter().any(|&triangle| {
        face_normal(&source.positions, triangle).dot(face_normal(&result.positions, triangle))
            <= 0.0
    }) {
        return Err("OffsetMesh folded a face. Try a smaller distance.".into());
    }
    if solid {
        let first_original = result.positions.len() as u32;
        result.positions.extend(source.positions);
        result.indices.extend(
            source
                .indices
                .iter()
                .map(|&[a, b, c]| [a + first_original, c + first_original, b + first_original]),
        );
        for (a, b) in boundary {
            result.indices.push([a, b, b + first_original]);
            result
                .indices
                .push([a, b + first_original, a + first_original]);
        }
        if distance < 0.0 {
            for triangle in &mut result.indices {
                triangle.swap(1, 2);
            }
        }
    }
    let expected_vertices = result.positions.len();
    let mut result = welded_mesh(&result, tolerance, false, MAX_SOLID_TRIANGLES * 8)?;
    if result.positions.len() != expected_vertices {
        return Err("OffsetMesh merged distinct vertices. Try a smaller distance.".into());
    }
    if solid {
        check_topology(&result.positions, &result.indices, tolerance)?;
        let mut budget = Budget::new();
        check_self_intersections(&result, tolerance, &mut budget)?;
        check_shell_winding(&result, tolerance, &mut budget)?;
    }
    result.recompute_normals();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Curve, Plane};

    fn open_panel() -> Mesh {
        let mut mesh = Mesh::box_mesh(&Plane::world_xy(), 3.0, 2.0, 1.0);
        mesh.indices = mesh.indices[2..4].to_vec();
        mesh
    }

    #[test]
    fn extruding_a_planar_ring_keeps_its_hole_and_seals_both_directions() {
        let ring = |min: f64, max: f64| Curve::Polyline {
            points: vec![
                Vec3::new(min, min, 3.0),
                Vec3::new(max, min, 3.0),
                Vec3::new(max, max, 3.0),
                Vec3::new(min, max, 3.0),
            ],
            closed: true,
        };
        let layer = crate::ops::planar_regions(&[ring(0.0, 4.0), ring(1.0, 3.0)], 64).unwrap();
        let [surface] = layer.as_slice() else {
            panic!("expected one region with a square hole");
        };
        assert!((surface.area() - 12.0).abs() < 1e-12);
        for thickness in [-1.5_f64, 1.5_f64] {
            let solid = extrude_planar_mesh(surface, Vec3::Z * thickness).unwrap();
            let check = crate::solid::check_mesh_topology(&solid, 1e-7).unwrap();
            assert_eq!(check.boundary_edges, 0);
            assert!(!check.has_integrity_issues());
            assert!((solid.volume() - 18.0).abs() < 1e-10);
            assert_eq!(solid.bbox().min.z, 3.0 + thickness.min(0.0));
            assert_eq!(solid.bbox().max.z, 3.0 + thickness.max(0.0));
        }
        assert!(extrude_planar_mesh(surface, Vec3::X).is_err());
    }

    #[test]
    fn positive_and_negative_offsets_close_the_open_panel_with_outward_faces() {
        for distance in [0.75_f64, -0.75] {
            let mesh = offset_mesh(&open_panel(), distance, true, 1e-7).unwrap();
            assert_eq!(mesh.triangle_count(), 12);
            assert!((mesh.volume() - 6.0 * distance.abs()).abs() < 1e-12);
            assert_eq!(mesh.bbox().min.z, 1.0 + distance.min(0.0));
            assert_eq!(mesh.bbox().max.z, 1.0 + distance.max(0.0));
        }
    }

    #[test]
    fn local_offset_welds_box_corners_and_moves_by_the_requested_distance() {
        let source = Mesh::box_mesh(&Plane::world_xy(), 2.0, 3.0, 4.0);
        let result = offset_mesh(&source, 0.5, false, 1e-7).unwrap();
        let component = 0.5 / 3.0_f64.sqrt();
        assert_eq!(result.vertex_count(), 8);
        assert!(
            result
                .bbox()
                .min
                .distance(Vec3::new(-component, -component, -component))
                < 1e-12
        );
        assert!(check_topology(&result.positions, &result.indices, 1e-7).is_ok());
        assert!(offset_mesh(&source, 0.5, true, 1e-7).is_err());
    }

    #[test]
    fn invalid_offset_inputs_report_an_error() {
        assert!(offset_mesh(&open_panel(), 0.0, false, 1e-7).is_err());
        let mut mesh = open_panel();
        mesh.indices.push(mesh.indices[0]);
        assert!(offset_mesh(&mesh, 1.0, false, 1e-7).is_err());
    }
}
