use crate::{Mesh, Vec3};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const MAX_VERTICES: usize = 500_000;
pub(crate) const MAX_FACES: usize = 1_000_000;

pub(crate) fn validate_mesh(mesh: &Mesh, name: &str, size_error: &str) -> Result<(), String> {
    if mesh.positions.len() > MAX_VERTICES || mesh.indices.len() > MAX_FACES {
        return Err(size_error.into());
    }
    if mesh.positions.iter().any(|pos| !pos.is_finite())
        || mesh
            .indices
            .iter()
            .flatten()
            .any(|index| *index as usize >= mesh.positions.len())
    {
        return Err(format!(
            "{name} needs a mesh with finite vertices and valid faces."
        ));
    }
    Ok(())
}

/// Refine shared mesh edges before mapping their vertices. Each supplied
/// sample varies linearly along an original edge.
pub(crate) fn deform_mesh(
    mesh: &Mesh,
    name: &str,
    size_error: &str,
    sample: impl Fn(Vec3) -> Result<f64, String>,
    needs_split: impl Fn(Vec3, Vec3, f64, f64) -> bool,
    transform: impl Fn(Vec3, f64) -> Result<Vec3, String>,
) -> Result<Mesh, String> {
    deform_mesh_with_faces(
        mesh,
        name,
        size_error,
        sample,
        needs_split,
        None::<fn([Vec3; 3], [f64; 3]) -> bool>,
        transform,
    )
}

pub(crate) fn deform_mesh_with_faces(
    mesh: &Mesh,
    name: &str,
    size_error: &str,
    sample: impl Fn(Vec3) -> Result<f64, String>,
    needs_split: impl Fn(Vec3, Vec3, f64, f64) -> bool,
    split_face: Option<impl Fn([Vec3; 3], [f64; 3]) -> bool>,
    transform: impl Fn(Vec3, f64) -> Result<Vec3, String>,
) -> Result<Mesh, String> {
    validate_mesh(mesh, name, size_error)?;
    let mut positions = mesh.positions.clone();
    let mut values = positions
        .iter()
        .copied()
        .map(sample)
        .collect::<Result<Vec<_>, _>>()?;
    let mut indices = mesh.indices.clone();
    for _ in 0..32 {
        let mut midpoints = BTreeMap::new();
        let mut faces = Vec::with_capacity(indices.len());
        let mut face_edges = BTreeSet::new();
        if let Some(split_face) = &split_face {
            for &[a, b, c] in &indices {
                let triangle = [a, b, c];
                if split_face(
                    triangle.map(|index| positions[index as usize]),
                    triangle.map(|index| values[index as usize]),
                ) {
                    for (u, v) in [(a, b), (b, c), (c, a)] {
                        face_edges
                            .insert(geometric_edge(positions[u as usize], positions[v as usize]));
                    }
                }
            }
        }
        for [a, b, c] in indices {
            let mut mids = [None; 3];
            for (slot, (left, right)) in mids.iter_mut().zip([(a, b), (b, c), (c, a)]) {
                let from = values[left as usize];
                let to = values[right as usize];
                let a = positions[left as usize];
                let b = positions[right as usize];
                let key = (left.min(right), left.max(right));
                if (!face_edges.is_empty() && face_edges.contains(&geometric_edge(a, b)))
                    || needs_split(a, b, from, to)
                {
                    let midpoint = if let Some(&index) = midpoints.get(&key) {
                        index
                    } else {
                        if positions.len() == MAX_VERTICES {
                            return Err(size_error.into());
                        }
                        let index = positions.len() as u32;
                        positions.push((a + b) * 0.5);
                        values.push(from * 0.5 + to * 0.5);
                        midpoints.insert(key, index);
                        index
                    };
                    *slot = Some(midpoint);
                }
            }
            split_triangle([a, b, c], mids, &mut faces);
            if faces.len() > MAX_FACES {
                return Err(size_error.into());
            }
        }
        if midpoints.is_empty() {
            for (point, value) in positions.iter_mut().zip(values) {
                *point = transform(*point, value)?;
            }
            if positions.iter().any(|position| !position.is_finite()) {
                return Err(format!("{name} exceeds the supported coordinate range."));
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
    Err(size_error.into())
}

// Faces with split normals can have separate indices for the same edge.
fn geometric_edge(a: Vec3, b: Vec3) -> ([u64; 3], [u64; 3]) {
    let key = |point: Vec3| {
        [point.x, point.y, point.z].map(|coord| if coord == 0.0 { 0 } else { coord.to_bits() })
    };
    let a = key(a);
    let b = key(b);
    (a.min(b), a.max(b))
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
