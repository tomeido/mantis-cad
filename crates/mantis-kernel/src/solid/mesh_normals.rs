use super::{tolerance_valid, welded_mesh, MAX_COORDINATE};
use crate::Mesh;
use std::collections::BTreeMap;

const MAX_TRIANGLES: usize = 32_768;

fn validate_mesh(mesh: &Mesh, operation: &str) -> Result<(), String> {
    if mesh.indices.is_empty()
        || mesh.triangle_count() > MAX_TRIANGLES
        || mesh.vertex_count() > MAX_TRIANGLES * 3
    {
        return Err(format!(
            "{operation} requires 1 to {MAX_TRIANGLES} triangles."
        ));
    }
    if mesh.positions.iter().any(|point| {
        !point.is_finite() || point.x.abs().max(point.y.abs()).max(point.z.abs()) > MAX_COORDINATE
    }) || mesh
        .indices
        .iter()
        .flatten()
        .any(|&id| id as usize >= mesh.positions.len())
    {
        return Err(format!(
            "{operation} requires valid face indices and finite vertices within ±1e9."
        ));
    }
    Ok(())
}

/// Recalculate vertex normals from the stored face winding.
pub fn rebuild_mesh_normals(mesh: &Mesh) -> Result<Mesh, String> {
    validate_mesh(mesh, "Rebuild Mesh Normals")?;
    let mut output = mesh.clone();
    output.recompute_normals();
    Ok(output)
}

/// Reverse the face winding and vertex normals without moving mesh positions.
pub fn flip_mesh(mesh: &Mesh) -> Result<Mesh, String> {
    validate_mesh(mesh, "Flip")?;
    let mut output = mesh.clone();
    for triangle in &mut output.indices {
        triangle.swap(1, 2);
    }
    if output.normals.len() == output.positions.len()
        && output.normals.iter().all(|normal| normal.is_finite())
    {
        for normal in &mut output.normals {
            *normal = -*normal;
        }
    } else {
        output.recompute_normals();
    }
    Ok(output)
}

/// Orient adjacent faces consistently and recompute their vertex normals.
/// Each connected piece keeps the orientation that requires the fewest flips.
pub fn unify_mesh_normals(mesh: &Mesh, tolerance: f64) -> Result<Mesh, String> {
    tolerance_valid(tolerance)?;
    let welded = welded_mesh(mesh, tolerance, false, MAX_TRIANGLES)?;
    let mut neighbors = vec![Vec::new(); welded.triangle_count()];
    let mut edges = BTreeMap::new();
    for (face, &[a, b, c]) in welded.indices.iter().enumerate() {
        for (from, to) in [(a, b), (b, c), (c, a)] {
            let edge = (from.min(to), from.max(to));
            let forward = from < to;
            let (other_face, other_forward, paired) =
                edges.entry(edge).or_insert((face, forward, false));
            if *other_face == face {
                continue;
            }
            if *paired {
                return Err("Unify Mesh Normals requires at most two faces per edge.".into());
            }
            let opposite_flip = *other_forward == forward;
            neighbors[face].push((*other_face, opposite_flip));
            neighbors[*other_face].push((face, opposite_flip));
            *paired = true;
        }
    }

    let mut output = mesh.clone();
    let mut flips = vec![None; mesh.triangle_count()];
    let mut stack = Vec::new();
    let mut component = Vec::new();
    for seed in 0..flips.len() {
        if flips[seed].is_some() {
            continue;
        }
        flips[seed] = Some(false);
        stack.push(seed);
        let mut flip_count = 0;
        while let Some(face) = stack.pop() {
            let flip = flips[face].unwrap();
            flip_count += usize::from(flip);
            component.push(face);
            for &(neighbor, opposite_flip) in &neighbors[face] {
                let required = flip ^ opposite_flip;
                match flips[neighbor] {
                    Some(previous) if previous != required => {
                        return Err("The mesh has a non-orientable connected piece.".into());
                    }
                    Some(_) => {}
                    None => {
                        flips[neighbor] = Some(required);
                        stack.push(neighbor);
                    }
                }
            }
        }
        let reverse_component = flip_count > component.len() - flip_count;
        for face in component.drain(..) {
            if flips[face].unwrap() ^ reverse_component {
                output.indices[face].swap(1, 2);
            }
        }
    }
    output.recompute_normals();
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Plane, Vec3};

    #[test]
    fn flip_changes_winding_and_normals_without_moving_vertices() {
        let initial = Mesh::box_mesh(&Plane::world_xy(), 2.0, 3.0, 4.0);
        let flipped = flip_mesh(&initial).unwrap();
        assert_eq!(flipped.positions, initial.positions);
        assert_eq!(
            flipped.normals,
            initial.normals.iter().map(|&n| -n).collect::<Vec<_>>()
        );
        assert!((flipped.volume() + initial.volume()).abs() < 1e-10);
        assert_eq!(flip_mesh(&flipped).unwrap(), initial);
        let missing = Mesh {
            normals: Vec::new(),
            ..initial
        };
        assert_eq!(flip_mesh(&missing).unwrap(), flipped);
    }

    #[test]
    fn rebuild_respects_winding_and_unify_repairs_a_reversed_face_across_a_flat_seam() {
        let clean = Mesh::box_mesh(&Plane::world_xy(), 2.0, 3.0, 4.0);
        let mut broken = clean.clone();
        broken.indices[0].swap(1, 2);
        broken.normals.clear();
        let rebuilt = rebuild_mesh_normals(&broken).unwrap();
        assert_eq!(rebuilt.indices, broken.indices);
        assert_eq!(rebuilt.normals.len(), clean.normals.len());
        assert_eq!(unify_mesh_normals(&broken, 1e-7).unwrap(), clean);
    }

    #[test]
    fn unify_rejects_edges_shared_by_more_than_two_faces() {
        let mesh = Mesh {
            positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z, -Vec3::Y],
            indices: vec![[0, 1, 2], [1, 0, 3], [0, 1, 4]],
            normals: Vec::new(),
        };
        assert!(unify_mesh_normals(&mesh, 1e-7).is_err());
        assert!(rebuild_mesh_normals(&mesh).is_ok());
    }
}
