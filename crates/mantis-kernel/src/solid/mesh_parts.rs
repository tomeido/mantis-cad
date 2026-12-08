use super::{component_root, tolerance_valid, welded_mesh};
use crate::Mesh;
use std::collections::BTreeMap;

const MAX_TRIANGLES: usize = 32_768;
const MAX_VERTICES: usize = MAX_TRIANGLES * 3;

/// Append complete meshes while preserving their geometry and hard normals.
pub fn join_meshes(meshes: &[&Mesh]) -> Result<Mesh, String> {
    if meshes.len() < 2 {
        return Err("Select at least two meshes to join.".into());
    }
    let mut joined = Mesh::new();
    for &mesh in meshes {
        if mesh.indices.is_empty()
            || mesh.positions.iter().any(|p| !p.is_finite())
            || mesh.normals.iter().any(|n| !n.is_finite())
            || mesh
                .indices
                .iter()
                .flatten()
                .any(|&id| id as usize >= mesh.positions.len())
        {
            return Err(
                "Join requires nonempty meshes with finite geometry and valid indices.".into(),
            );
        }
        if joined
            .triangle_count()
            .saturating_add(mesh.triangle_count())
            > MAX_TRIANGLES
            || joined.vertex_count().saturating_add(mesh.vertex_count()) > MAX_VERTICES
        {
            return Err(format!("Joined meshes can contain at most {MAX_TRIANGLES} triangles and {MAX_VERTICES} vertices."));
        }
        if mesh.positions.len() == mesh.normals.len() {
            joined.append(mesh);
        } else {
            let mut repaired = (*mesh).clone();
            repaired.recompute_normals();
            joined.append(&repaired);
        }
    }
    Ok(joined)
}

/// Find triangle islands by shared geometric edges. Welding is used for the
/// connectivity test, and outputs keep the original vertex positions and normals.
pub fn split_disjoint_mesh(mesh: &Mesh, tolerance: f64) -> Result<Vec<Mesh>, String> {
    tolerance_valid(tolerance)?;
    let welded = welded_mesh(mesh, tolerance, false, MAX_TRIANGLES)?;
    if mesh.normals.iter().any(|n| !n.is_finite()) {
        return Err("Mesh normals must be finite.".into());
    }
    let mut parents: Vec<_> = (0..welded.indices.len()).collect();
    let mut edge_faces = BTreeMap::new();
    for (face, &[a, b, c]) in welded.indices.iter().enumerate() {
        for (u, v) in [(a, b), (b, c), (c, a)] {
            let first = *edge_faces.entry((u.min(v), u.max(v))).or_insert(face);
            let left = component_root(&mut parents, first);
            let right = component_root(&mut parents, face);
            parents[left.max(right)] = left.min(right);
        }
    }
    let mut groups: BTreeMap<usize, Vec<[u32; 3]>> = BTreeMap::new();
    for (face, &triangle) in mesh.indices.iter().enumerate() {
        groups
            .entry(component_root(&mut parents, face))
            .or_default()
            .push(triangle);
    }

    let has_normals = mesh.normals.len() == mesh.positions.len();
    let mut parts = Vec::with_capacity(groups.len());
    for triangles in groups.into_values() {
        let mut part = Mesh::new();
        let mut vertices = BTreeMap::new();
        for triangle in triangles {
            part.indices.push(triangle.map(|id| {
                *vertices.entry(id).or_insert_with(|| {
                    let new_id = part.positions.len() as u32;
                    part.positions.push(mesh.positions[id as usize]);
                    if has_normals {
                        part.normals.push(mesh.normals[id as usize]);
                    }
                    new_id
                })
            }));
        }
        if !has_normals {
            part.recompute_normals();
        }
        parts.push(part);
    }
    Ok(parts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Plane, Vec3};

    #[test]
    fn split_keeps_hard_shading_and_separates_vertex_only_contact() {
        let left = Mesh::box_mesh(&Plane::world_xy(), 1.0, 1.0, 1.0);
        let right = Mesh::box_mesh(&Plane::world_xy_at(Vec3::new(1.0, 1.0, 1.0)), 2.0, 2.0, 2.0);
        assert_eq!(split_disjoint_mesh(&left, 1e-7).unwrap().len(), 1);
        let joined = join_meshes(&[&left, &right]).unwrap();
        assert_eq!(
            joined.vertex_count(),
            left.vertex_count() + right.vertex_count()
        );
        assert_eq!(
            joined.normals,
            [left.normals.as_slice(), right.normals.as_slice()].concat()
        );
        let parts = split_disjoint_mesh(&joined, 1e-7).unwrap();
        assert_eq!(parts.len(), 2);
        for (part, original) in parts.iter().zip([left, right]) {
            assert_eq!(part.bbox(), original.bbox());
            assert_eq!(part.vertex_count(), original.vertex_count());
            assert_eq!(part.triangle_count(), original.triangle_count());
            assert!((part.volume() - original.volume()).abs() < 1e-10);
            for pair in part.positions.iter().zip(&part.normals) {
                assert!(original
                    .positions
                    .iter()
                    .zip(&original.normals)
                    .any(|original| pair == original));
            }
        }
    }
}
