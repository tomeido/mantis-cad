use super::mesh_parts::{valid_vertex_normals, welded_face_data};
use super::{component_root, MAX_COORDINATE, MAX_WORK};
use crate::{Mesh, Vec3};
use std::collections::BTreeMap;

struct SeamSide {
    vertices: [u32; 2],
    normal: Vec3,
}

/// Weld coincident endpoints of shared mesh edges whose face normals are
/// within the requested angle. Keep the original face order and winding.
pub fn weld_mesh(mesh: &Mesh, angle: f64, tolerance: f64) -> Result<Mesh, String> {
    if !(0.0..=std::f64::consts::PI).contains(&angle) {
        return Err("Weld angle must be between 0 and 180 degrees.".into());
    }
    let (_, topology) = welded_face_data(mesh, tolerance)?;
    let mut seam_sides: BTreeMap<_, Vec<SeamSide>> = BTreeMap::new();
    for (&face, [a, b, c]) in mesh.indices.iter().zip(topology) {
        if a == b || b == c || c == a {
            continue;
        }
        let Some(normal) = face_unit_normal(mesh, face) else {
            continue;
        };
        for (u, v, from, to) in [
            (a, b, face[0], face[1]),
            (b, c, face[1], face[2]),
            (c, a, face[2], face[0]),
        ] {
            let (edge, vertices) = if u < v {
                ((u, v), [from, to])
            } else {
                ((v, u), [to, from])
            };
            seam_sides
                .entry(edge)
                .or_default()
                .push(SeamSide { vertices, normal });
        }
    }

    let mut parents: Vec<_> = (0..mesh.positions.len()).collect();
    let minimum_dot = angle.cos();
    let mut remaining_comparisons = MAX_WORK;
    for sides in seam_sides.into_values() {
        if angle == std::f64::consts::PI {
            if let Some((first, others)) = sides.split_first() {
                for side in others {
                    merge_side_vertices(&mut parents, first.vertices, side.vertices);
                }
            }
            continue;
        }
        let comparisons = sides.len().saturating_mul(sides.len().saturating_sub(1)) / 2;
        remaining_comparisons = remaining_comparisons
            .checked_sub(comparisons)
            .ok_or("Weld found too many faces sharing the same edges to compare their angles.")?;
        for (i, first) in sides.iter().enumerate() {
            for side in &sides[i + 1..] {
                if first.normal.dot(side.normal) + 8.0 * f64::EPSILON >= minimum_dot {
                    merge_side_vertices(&mut parents, first.vertices, side.vertices);
                }
            }
        }
    }
    if parents.iter().enumerate().all(|(id, &parent)| id == parent) {
        return Ok(mesh.clone());
    }

    let mut result = Mesh::new();
    let mut remap = Vec::with_capacity(mesh.vertex_count());
    let mut welded = Vec::new();
    for (id, &position) in mesh.positions.iter().enumerate() {
        let root = component_root(&mut parents, id);
        if id == root {
            remap.push(result.positions.len() as u32);
            result.positions.push(position);
            welded.push(false);
        } else {
            let mapped = remap[root];
            remap.push(mapped);
            welded[mapped as usize] = true;
        }
    }
    result.indices = mesh
        .indices
        .iter()
        .map(|face| face.map(|id| remap[id as usize]))
        .collect();
    result.recompute_normals();
    if valid_vertex_normals(mesh) {
        for (original, mapped) in remap.into_iter().enumerate() {
            let mapped = mapped as usize;
            if !welded[mapped] {
                result.normals[mapped] = mesh.normals[original];
            }
        }
    }
    Ok(result)
}

fn face_unit_normal(mesh: &Mesh, face: [u32; 3]) -> Option<Vec3> {
    let [origin, left, right] = face.map(|id| mesh.positions[id as usize]);
    let cross = (left - origin).cross(right - origin);
    let length = cross.x.hypot(cross.y).hypot(cross.z);
    (length > 0.0).then(|| cross / length)
}

fn merge_side_vertices(parents: &mut [usize], first: [u32; 2], second: [u32; 2]) {
    for (a, b) in first.into_iter().zip(second) {
        let a = component_root(parents, a as usize);
        let b = component_root(parents, b as usize);
        parents[a.max(b)] = a.min(b);
    }
}

struct CornerSide {
    corners: [usize; 2],
    normal: Vec3,
}

/// Split shared vertices into incident face groups across edges at or above
/// the requested crease angle. Each new vertex keeps the original position.
pub fn unweld_mesh(mesh: &Mesh, angle: f64, modify_normals: bool) -> Result<Mesh, String> {
    if !(0.0..=std::f64::consts::PI).contains(&angle) {
        return Err("Unweld angle must be between 0 and 180 degrees.".into());
    }
    if mesh.positions.iter().any(|point| {
        !point.is_finite() || point.x.abs().max(point.y.abs()).max(point.z.abs()) > MAX_COORDINATE
    }) || mesh
        .indices
        .iter()
        .flatten()
        .any(|&id| id as usize >= mesh.vertex_count())
    {
        return Err("Unweld needs valid face indices and finite vertices within ±1e9.".into());
    }
    let corner_count = mesh
        .triangle_count()
        .checked_mul(3)
        .ok_or("Too many mesh corners.")?;
    let mut parents: Vec<_> = (0..corner_count).collect();
    let mut edges: BTreeMap<_, Vec<CornerSide>> = BTreeMap::new();
    let mut valid_faces = Vec::with_capacity(mesh.triangle_count());
    for (face_index, &face) in mesh.indices.iter().enumerate() {
        let normal = face_unit_normal(mesh, face);
        valid_faces.push(normal.is_some());
        let Some(normal) = normal else { continue };
        let start = face_index * 3;
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            let ((u, v), corners) = if face[a] < face[b] {
                ((face[a], face[b]), [start + a, start + b])
            } else {
                ((face[b], face[a]), [start + b, start + a])
            };
            edges
                .entry((u, v))
                .or_default()
                .push(CornerSide { corners, normal });
        }
    }
    let minimum_dot = angle.cos() + 8.0 * f64::EPSILON;
    let mut remaining_comparisons = MAX_WORK;
    for sides in edges.into_values() {
        let comparisons = sides.len().saturating_mul(sides.len().saturating_sub(1)) / 2;
        remaining_comparisons = remaining_comparisons
            .checked_sub(comparisons)
            .ok_or("Unweld found too many faces sharing the same edges to compare their angles.")?;
        for (i, first) in sides.iter().enumerate() {
            for side in &sides[i + 1..] {
                if first.normal.dot(side.normal) > minimum_dot {
                    for (a, b) in first.corners.into_iter().zip(side.corners) {
                        let a = component_root(&mut parents, a);
                        let b = component_root(&mut parents, b);
                        parents[a.max(b)] = a.min(b);
                    }
                }
            }
        }
    }

    let mut result = mesh.clone();
    if !valid_vertex_normals(mesh) {
        result.recompute_normals();
    }
    let mut first_fan = vec![true; mesh.vertex_count()];
    let mut assignment = vec![None; corner_count];
    let mut split = vec![false; mesh.vertex_count()];
    for (face_index, indices) in result.indices.iter_mut().enumerate() {
        if !valid_faces[face_index] {
            continue;
        }
        for (corner, id) in indices.iter_mut().enumerate() {
            let original = *id as usize;
            let root = component_root(&mut parents, face_index * 3 + corner);
            *id = if let Some(assigned) = assignment[root] {
                assigned
            } else if first_fan[original] {
                first_fan[original] = false;
                assignment[root] = Some(*id);
                *id
            } else {
                let new_index = u32::try_from(result.positions.len())
                    .map_err(|_| "Unweld produced too many vertices.")?;
                result.positions.push(mesh.positions[original]);
                result.normals.push(result.normals[original]);
                split[original] = true;
                assignment[root] = Some(new_index);
                new_index
            };
        }
    }
    if result.vertex_count() == mesh.vertex_count() {
        return Ok(mesh.clone());
    }
    if modify_normals {
        let original_normals = result.normals[..mesh.vertex_count()].to_vec();
        result.recompute_normals();
        for (id, &was_split) in split.iter().enumerate() {
            if !was_split {
                result.normals[id] = original_normals[id];
            }
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Plane;

    #[test]
    fn unweld_restores_box_creases_and_can_keep_smooth_vertex_normals() {
        let box_mesh = Mesh::box_mesh(&Plane::world_xy(), 2.0, 3.0, 4.0);
        let smooth = weld_mesh(&box_mesh, std::f64::consts::PI, 1e-7).unwrap();
        let kept = unweld_mesh(&smooth, 45.0_f64.to_radians(), false).unwrap();
        let creased = unweld_mesh(&smooth, 45.0_f64.to_radians(), true).unwrap();
        assert_eq!(kept.vertex_count(), 24);
        assert_eq!(creased.indices, kept.indices);
        assert_eq!(creased.positions, kept.positions);
        assert_eq!(creased.volume(), box_mesh.volume());
        for (position, normal) in kept.positions.iter().zip(&kept.normals) {
            let before = smooth
                .positions
                .iter()
                .position(|value| value == position)
                .unwrap();
            assert_eq!(*normal, smooth.normals[before]);
        }
        assert!(creased.normals.iter().all(|normal| {
            normal.x.abs() == 1.0 || normal.y.abs() == 1.0 || normal.z.abs() == 1.0
        }));
    }

    #[test]
    fn weld_respects_the_crease_angle_and_preserves_mesh_geometry() {
        let original = Mesh::box_mesh(&Plane::world_xy(), 2.0, 3.0, 4.0);
        assert_eq!(
            weld_mesh(&original, 45.0_f64.to_radians(), 1e-7).unwrap(),
            original
        );
        let welded = weld_mesh(&original, 90.0_f64.to_radians(), 1e-7).unwrap();
        assert_eq!(welded.vertex_count(), 8);
        assert_eq!(welded.triangle_count(), original.triangle_count());
        assert_eq!(welded.bbox(), original.bbox());
        assert_eq!(welded.volume(), original.volume());
        assert!(welded.normals.iter().all(|normal| normal.is_finite()));
    }

    #[test]
    fn weld_does_not_merge_vertices_that_only_touch_at_a_point() {
        let surface = Mesh {
            positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::ZERO, -Vec3::X, -Vec3::Y],
            indices: vec![[0, 1, 2], [3, 4, 5]],
            ..Mesh::default()
        };
        assert_eq!(
            weld_mesh(&surface, std::f64::consts::PI, 1e-7).unwrap(),
            surface
        );
    }
}
