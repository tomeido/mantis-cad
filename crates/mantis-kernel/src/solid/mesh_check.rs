use super::{tolerance_valid, Weld, MAX_COORDINATE};
use crate::Mesh;
use std::collections::{BTreeMap, BTreeSet};

const MAX_TRIANGLES: usize = 131_072;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct MeshCheck {
    pub vertices: usize,
    pub triangles: usize,
    pub invalid_vertices: usize,
    pub invalid_triangles: usize,
    pub degenerate_triangles: usize,
    pub duplicate_triangles: usize,
    pub boundary_edges: usize,
    pub non_manifold_edges: usize,
    pub inconsistent_edges: usize,
    pub invalid_normals: usize,
    pub missing_normals: bool,
}

pub fn check_mesh(mesh: &Mesh, tolerance: f64) -> Result<MeshCheck, String> {
    tolerance_valid(tolerance)?;
    let max_vertices = MAX_TRIANGLES;
    if mesh.triangle_count() > MAX_TRIANGLES || mesh.vertex_count() > max_vertices {
        return Err(format!(
            "Mesh Check supports up to {MAX_TRIANGLES} triangles and {max_vertices} vertices."
        ));
    }

    let mut counters = MeshCheck {
        vertices: mesh.vertex_count(),
        triangles: mesh.triangle_count(),
        invalid_normals: mesh.normals.iter().filter(|n| !n.is_finite()).count(),
        missing_normals: mesh.normals.len() != mesh.vertex_count(),
        ..Default::default()
    };
    let mut weld = Weld::new(tolerance);
    let mut vertices = Vec::with_capacity(mesh.positions.len());
    for &point in &mesh.positions {
        let vertex = if point.is_finite()
            && point.x.abs().max(point.y.abs()).max(point.z.abs()) <= MAX_COORDINATE
        {
            Some(weld.add(point)?)
        } else {
            counters.invalid_vertices += 1;
            None
        };
        vertices.push(vertex);
    }

    let mut triangles = BTreeSet::new();
    let mut edges: BTreeMap<_, (usize, isize)> = BTreeMap::new();
    for face in &mesh.indices {
        let [Some(a), Some(b), Some(c)] =
            face.map(|vertex| vertices.get(vertex as usize).copied().flatten())
        else {
            counters.invalid_triangles += 1;
            continue;
        };
        let [origin, left, right] = [a, b, c].map(|index| weld.points[index as usize]);
        if (left - origin).cross(right - origin).length() <= tolerance * tolerance {
            counters.degenerate_triangles += 1;
            continue;
        }
        let mut key = [a, b, c];
        key.sort_unstable();
        if !triangles.insert(key) {
            counters.duplicate_triangles += 1;
            continue;
        }
        for (from, to) in [(a, b), (b, c), (c, a)] {
            let (count, direction) = edges.entry((from.min(to), from.max(to))).or_default();
            *count += 1;
            *direction += if from < to { 1 } else { -1 };
        }
    }
    for (count, direction) in edges.into_values() {
        match count {
            1 => counters.boundary_edges += 1,
            2 if direction != 0 => counters.inconsistent_edges += 1,
            3.. => counters.non_manifold_edges += 1,
            _ => {}
        }
    }
    Ok(counters)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Plane, Vec3};

    #[test]
    fn finds_bad_faces_and_edges_without_counting_flat_shading_seams() {
        let closed = Mesh::box_mesh(&Plane::world_xy(), 2.0, 2.0, 2.0);
        assert_eq!(
            check_mesh(&closed, 1e-7).unwrap(),
            MeshCheck {
                vertices: 24,
                triangles: 12,
                ..Default::default()
            }
        );
        let mut mesh = Mesh {
            positions: vec![
                Vec3::ZERO,
                Vec3::X,
                Vec3::Y,
                Vec3::Z,
                Vec3::new(f64::NAN, 0.0, 0.0),
            ],
            indices: vec![
                [0, 1, 2],
                [0, 1, 3],
                [2, 1, 0],
                [0, 1, 1],
                [0, 2, 4],
                [0, 1, 8],
            ],
            ..Default::default()
        };
        let report = check_mesh(&mesh, 1e-7).unwrap();
        assert_eq!(report.boundary_edges, 4);
        assert_eq!(report.inconsistent_edges, 1);
        assert_eq!(report.invalid_vertices, 1);
        assert_eq!(report.invalid_triangles, 2);
        assert_eq!(report.duplicate_triangles, 1);
        assert_eq!(report.degenerate_triangles, 1);
        assert!(report.missing_normals);
        mesh.positions.push(Vec3::new(0.0, -1.0, 0.0));
        mesh.indices.push([0, 1, 5]);
        let report = check_mesh(&mesh, 1e-7).unwrap();
        assert_eq!(report.non_manifold_edges, 1);
        assert_eq!(report.inconsistent_edges, 0);
    }
}
