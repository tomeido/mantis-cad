use super::mesh_parts::{valid_vertex_normals, welded_face_data};
use super::{component_root, MAX_WORK};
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
        let [origin, left, right] = face.map(|id| mesh.positions[id as usize]);
        let cross = (left - origin).cross(right - origin);
        let area_twice = cross.x.hypot(cross.y).hypot(cross.z);
        if area_twice == 0.0 {
            continue;
        }
        let normal = cross / area_twice;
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

fn merge_side_vertices(parents: &mut [usize], first: [u32; 2], second: [u32; 2]) {
    for (a, b) in first.into_iter().zip(second) {
        let a = component_root(parents, a as usize);
        let b = component_root(parents, b as usize);
        parents[a.max(b)] = a.min(b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Plane;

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
