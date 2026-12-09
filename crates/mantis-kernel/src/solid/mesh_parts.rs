use super::{component_root, tolerance_valid, welded_mesh, Weld, MAX_COORDINATE};
use crate::{Mesh, Vec3};
use std::collections::{BTreeMap, BTreeSet};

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

/// Remove zero-area faces and compact the vertices referenced by the remaining
/// faces. Preserve separate vertices even when their positions coincide.
pub fn cull_degenerate_mesh_faces(mesh: &Mesh) -> Result<Mesh, String> {
    if mesh.positions.iter().any(|point| {
        !point.is_finite() || point.x.abs().max(point.y.abs()).max(point.z.abs()) > MAX_COORDINATE
    }) {
        return Err("CullDegenerateMeshFaces needs finite vertices within ±1e9.".into());
    }
    let mut faces = Vec::with_capacity(mesh.indices.len());
    for &face in &mesh.indices {
        let [Some(a), Some(b), Some(c)] = face.map(|id| mesh.positions.get(id as usize)) else {
            return Err("CullDegenerateMeshFaces needs valid face indices.".into());
        };
        if (*b - *a).cross(*c - *a) != Vec3::ZERO {
            faces.push(face);
        }
    }
    if faces.is_empty() {
        return Err("CullDegenerateMeshFaces needs at least one nondegenerate face.".into());
    }
    if faces.len() == mesh.indices.len() {
        return Ok(mesh.clone());
    }
    Ok(mesh_from_faces(mesh, faces, valid_vertex_normals(mesh)))
}

/// Keep the first occurrence of each geometric triangle and separate later
/// copies, using welded positions for comparison and original indices for output.
pub fn extract_duplicate_mesh_faces(
    mesh: &Mesh,
    tolerance: f64,
) -> Result<(Mesh, Option<Mesh>), String> {
    let (positions, welded_faces) = welded_face_data(mesh, tolerance)?;
    let mut seen = BTreeSet::new();
    let mut retained = Vec::with_capacity(mesh.indices.len());
    let mut duplicates = Vec::new();
    for (&face, mut key) in mesh.indices.iter().zip(welded_faces) {
        let has_area = welded_face_has_area(&positions, key, tolerance);
        key.sort_unstable();
        if has_area && !seen.insert(key) {
            duplicates.push(face);
        } else {
            retained.push(face);
        }
    }
    if duplicates.is_empty() {
        return Ok((mesh.clone(), None));
    }
    let keep_normals = valid_vertex_normals(mesh);
    Ok((
        mesh_from_faces(mesh, retained, keep_normals),
        Some(mesh_from_faces(mesh, duplicates, keep_normals)),
    ))
}

/// Split faces incident to edges with at least the requested distinct face
/// count. With hanging-only enabled, each extracted face also has a naked edge.
pub fn extract_nonmanifold_mesh_faces(
    mesh: &Mesh,
    minimum_face_count: usize,
    hanging_only: bool,
    tolerance: f64,
) -> Result<Vec<Mesh>, String> {
    if minimum_face_count < 3 {
        return Err("MinimumFaceCount must be at least 3.".into());
    }
    let (positions, welded_faces) = welded_face_data(mesh, tolerance)?;
    let mut edge_counts = BTreeMap::<_, usize>::new();
    let mut seen = BTreeSet::new();
    let edge = |a: u32, b: u32| (a.min(b), a.max(b));
    let faces: Vec<_> = welded_faces
        .into_iter()
        .map(|mut face| {
            if !welded_face_has_area(&positions, face, tolerance) {
                return None;
            }
            face.sort_unstable();
            let [a, b, c] = face;
            let edges = [edge(a, b), edge(b, c), edge(a, c)];
            if seen.insert(face) {
                for edge in edges {
                    *edge_counts.entry(edge).or_default() += 1;
                }
            }
            Some(edges)
        })
        .collect();
    let mut remaining = Vec::new();
    let mut extracted = Vec::new();
    for (&face, edges) in mesh.indices.iter().zip(faces) {
        let affected = edges.is_some_and(|edges| {
            let counts = edges.map(|edge| edge_counts[&edge]);
            counts.iter().any(|&count| count >= minimum_face_count)
                && (!hanging_only || counts.contains(&1))
        });
        if affected {
            extracted.push(face);
        } else {
            remaining.push(face);
        }
    }
    if extracted.is_empty() {
        return Ok(Vec::new());
    }
    let keep_normals = valid_vertex_normals(mesh);
    let mut parts = Vec::with_capacity(2);
    if !remaining.is_empty() {
        parts.push(mesh_from_faces(mesh, remaining, keep_normals));
    }
    parts.push(mesh_from_faces(mesh, extracted, keep_normals));
    Ok(parts)
}

pub(super) fn welded_face_data(
    mesh: &Mesh,
    tolerance: f64,
) -> Result<(Vec<Vec3>, Vec<[u32; 3]>), String> {
    tolerance_valid(tolerance)?;
    let mut weld = Weld::with_vertex_limit(tolerance, mesh.vertex_count());
    let vertices = mesh
        .positions
        .iter()
        .map(|&point| weld.add(point))
        .collect::<Result<Vec<_>, _>>()?;
    let faces = mesh
        .indices
        .iter()
        .map(
            |face| match face.map(|id| vertices.get(id as usize).copied()) {
                [Some(a), Some(b), Some(c)] => Ok([a, b, c]),
                _ => Err("Mesh operations need valid face indices.".to_owned()),
            },
        )
        .collect::<Result<Vec<_>, _>>()?;
    Ok((weld.points, faces))
}

fn welded_face_has_area(positions: &[Vec3], face: [u32; 3], tolerance: f64) -> bool {
    let [origin, left, right] = face.map(|id| positions[id as usize]);
    (left - origin).cross(right - origin).length() > tolerance * tolerance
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
    Ok(groups
        .into_values()
        .map(|triangles| mesh_from_faces(mesh, triangles, has_normals))
        .collect())
}

pub(super) fn mesh_from_faces(mesh: &Mesh, triangles: Vec<[u32; 3]>, keep_normals: bool) -> Mesh {
    let mut part = Mesh::new();
    let mut vertices = BTreeMap::new();
    for triangle in triangles {
        part.indices.push(triangle.map(|id| {
            *vertices.entry(id).or_insert_with(|| {
                let new_id = part.positions.len() as u32;
                part.positions.push(mesh.positions[id as usize]);
                if keep_normals {
                    part.normals.push(mesh.normals[id as usize]);
                }
                new_id
            })
        }));
    }
    if !keep_normals {
        part.recompute_normals();
    }
    part
}

pub(super) fn valid_vertex_normals(mesh: &Mesh) -> bool {
    mesh.normals.len() == mesh.positions.len()
        && mesh.normals.iter().all(|normal| normal.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Plane, Vec3};

    #[test]
    fn nonmanifold_extraction_distinguishes_hanging_faces_and_counts_distinct_neighbors() {
        let mesh = Mesh {
            positions: vec![
                Vec3::ZERO,
                Vec3::X,
                Vec3::Y,
                Vec3::Z,
                -Vec3::Y,
                Vec3::X + Vec3::Y,
            ],
            indices: vec![
                [0, 1, 2],
                [0, 3, 1],
                [0, 1, 4],
                [0, 2, 5],
                [1, 5, 2],
                [4, 1, 0],
            ],
            ..Mesh::default()
        };
        let all = extract_nonmanifold_mesh_faces(&mesh, 3, false, 1e-7).unwrap();
        assert_eq!(
            all.iter().map(Mesh::triangle_count).collect::<Vec<_>>(),
            [2, 4]
        );
        let hanging = extract_nonmanifold_mesh_faces(&mesh, 3, true, 1e-7).unwrap();
        assert_eq!(
            hanging.iter().map(Mesh::triangle_count).collect::<Vec<_>>(),
            [3, 3]
        );
        assert!(extract_nonmanifold_mesh_faces(&mesh, 4, false, 1e-7)
            .unwrap()
            .is_empty());
        let entirely_affected = Mesh {
            indices: mesh.indices[..3].to_vec(),
            ..mesh
        };
        let parts = extract_nonmanifold_mesh_faces(&entirely_affected, 3, false, 1e-7).unwrap();
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].triangle_count(), 3);
    }

    #[test]
    fn duplicate_extraction_uses_geometric_vertices_and_preserves_face_winding() {
        let original = Mesh {
            positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y],
            normals: vec![Vec3::Z; 3],
            indices: vec![[0, 1, 2]],
        };
        let repeated = Mesh {
            positions: original.positions.clone(),
            normals: vec![-Vec3::Z; 3],
            indices: vec![[0, 2, 1]],
        };
        let joined = join_meshes(&[&original, &repeated, &repeated]).unwrap();
        let (clean, copies) = extract_duplicate_mesh_faces(&joined, 1e-7).unwrap();
        let copies = copies.unwrap();
        assert_eq!(clean, original);
        assert_eq!(copies.indices.len(), 2);
        assert_eq!(copies.positions.len(), 6);
        assert_eq!(copies.normals, vec![-Vec3::Z; 6]);
        let [a, b, c] = copies.indices[0].map(|id| copies.positions[id as usize]);
        assert!((b - a).cross(c - a).z < 0.0);
        assert_eq!(
            extract_duplicate_mesh_faces(&clean, 1e-7).unwrap(),
            (clean, None)
        );
    }

    #[test]
    fn culling_preserves_unwelded_vertices_and_removes_degenerate_faces() {
        let source = Mesh {
            positions: vec![
                Vec3::ZERO,
                Vec3::X,
                Vec3::Y,
                Vec3::ZERO,
                Vec3::Z,
                Vec3::X * 2.0,
            ],
            normals: vec![Vec3::Z, Vec3::Z, Vec3::Z, Vec3::Y, Vec3::Y, Vec3::Y],
            indices: vec![[0, 1, 2], [3, 4, 1], [0, 1, 5], [0, 3, 4], [2, 2, 3]],
        };
        let clean = cull_degenerate_mesh_faces(&source).unwrap();
        assert_eq!(clean.indices, vec![[0, 1, 2], [3, 4, 1]]);
        assert_eq!(clean.positions, source.positions[..5]);
        assert_eq!(clean.normals, source.normals[..5]);
        assert_eq!(cull_degenerate_mesh_faces(&clean).unwrap(), clean);
        assert!(cull_degenerate_mesh_faces(&Mesh {
            indices: vec![[0, 1, 5]],
            ..source
        })
        .is_err());
    }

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
