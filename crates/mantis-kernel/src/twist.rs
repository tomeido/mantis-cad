use crate::{Mesh, Vec3};
use std::collections::BTreeMap;
use std::f64::consts::PI;

const MAX_TWIST_STEP: f64 = PI / 12.0;
const MAX_VERTICES: usize = 500_000;
const MAX_FACES: usize = 1_000_000;
const MESH_LIMIT: &str = "Twist exceeds the mesh size limit. Use a longer axis or smaller angle.";

/// Twist a mesh around a straight axis, applying `angle` at `start` and zero
/// at `end`. The rotation changes linearly along the complete axis.
pub fn twist_mesh(mesh: &Mesh, start: Vec3, end: Vec3, angle: f64) -> Result<Mesh, String> {
    let delta = end - start;
    let length = delta.length();
    let axis = delta.normalized();
    if !start.is_finite() || !end.is_finite() || !length.is_finite() || axis == Vec3::ZERO {
        return Err("Twist needs two distinct, finite axis points.".into());
    }
    if !angle.is_finite() {
        return Err("Twist needs a finite angle.".into());
    }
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
        .map(|position| angle * (1.0 - (*position - start).dot(axis) / length))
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
                let relative = *point - start;
                let along = axis * relative.dot(axis);
                let radial = relative - along;
                let (sin, cos) = rotation.sin_cos();
                *point = start + along + radial * cos + axis.cross(radial) * sin;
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
