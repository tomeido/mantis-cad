use super::{Weld, MAX_COORDINATE};
use crate::{Mesh, Vec3};
use std::collections::{BTreeMap, BTreeSet};

const MAX_TRIANGLES: usize = 32_768;
const TOLERANCE: f64 = 1e-7;

/// Average neighboring mesh vertices simultaneously on the selected world axes.
/// Keep coincident render vertices together while retaining their separate indices.
pub fn smooth_mesh(
    mesh: &Mesh,
    factor: f64,
    steps: usize,
    axes: [bool; 3],
    fix_boundary: bool,
) -> Result<Mesh, String> {
    if !(-1.0..=2.0).contains(&factor) || !(1..=64).contains(&steps) || !axes.contains(&true) {
        return Err(
            "Smooth requires a factor from -1 to 2, 1 to 64 steps, and at least one axis.".into(),
        );
    }
    if mesh.indices.is_empty()
        || mesh.indices.len() > MAX_TRIANGLES
        || mesh.positions.len() > MAX_TRIANGLES * 3
    {
        return Err(format!(
            "Smooth needs a mesh with 1 to {MAX_TRIANGLES} triangles."
        ));
    }
    let mut weld = Weld::with_vertex_limit(TOLERANCE, mesh.positions.len());
    let remap = mesh
        .positions
        .iter()
        .map(|&p| weld.add(p))
        .collect::<Result<Vec<_>, _>>()?;
    let mut edge_uses = BTreeMap::<[u32; 2], usize>::new();
    let mut seen = BTreeSet::new();
    for triangle in &mesh.indices {
        let [Some(&a), Some(&b), Some(&c)] = triangle.map(|id| remap.get(id as usize)) else {
            return Err("Smooth requires valid triangle indices.".into());
        };
        let [p, q, r] = [a, b, c].map(|id| weld.points[id as usize]);
        if (q - p).cross(r - p).length() <= TOLERANCE * TOLERANCE {
            return Err("Smooth requires nondegenerate mesh faces.".into());
        }
        let mut triangle = [a, b, c];
        triangle.sort_unstable();
        if seen.insert(triangle) {
            for (a, b) in [(a, b), (b, c), (c, a)] {
                *edge_uses.entry([a.min(b), a.max(b)]).or_default() += 1;
            }
        }
    }
    let mut neighbors = vec![Vec::new(); weld.points.len()];
    let mut locked = vec![false; weld.points.len()];
    for ([a, b], count) in edge_uses {
        let (a, b) = (a as usize, b as usize);
        neighbors[a].push(b);
        neighbors[b].push(a);
        if count > 2 || (fix_boundary && count == 1) {
            locked[a] = true;
            locked[b] = true;
        }
    }

    let mut points = weld.points.clone();
    let mut next = points.clone();
    let axis_mask = axes.map(|enabled| if enabled { 1.0 } else { 0.0 });
    for _ in 0..steps {
        for (id, &point) in points.iter().enumerate() {
            next[id] = point;
            if locked[id] || neighbors[id].is_empty() {
                continue;
            }
            let shift = neighbors[id].iter().fold(Vec3::ZERO, |sum, &neighbor| {
                sum + (points[neighbor] - point)
            }) * (factor / neighbors[id].len() as f64);
            next[id] = point
                + Vec3::new(
                    shift.x * axis_mask[0],
                    shift.y * axis_mask[1],
                    shift.z * axis_mask[2],
                );
        }
        if next
            .iter()
            .any(|p| !p.is_finite() || p.x.abs().max(p.y.abs()).max(p.z.abs()) > MAX_COORDINATE)
        {
            return Err("Smooth moved a vertex outside the supported coordinate range.".into());
        }
        std::mem::swap(&mut points, &mut next);
    }
    let mut result = mesh.clone();
    for (vertex, group) in result.positions.iter_mut().zip(remap) {
        let group = group as usize;
        *vertex = *vertex + (points[group] - weld.points[group]);
    }
    if result.indices.iter().any(|&face| {
        let [a, b, c] = face.map(|id| result.positions[id as usize]);
        (b - a).cross(c - a).length() <= TOLERANCE * TOLERANCE
    }) {
        return Err("Smooth collapsed a triangle. Try a smaller factor or fewer steps.".into());
    }
    result.recompute_normals();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solid::validate_closed;

    #[test]
    fn smooths_only_enabled_axes_and_leaves_naked_edges_fixed() {
        let input = Mesh {
            positions: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(4.0, 0.0, 0.0),
                Vec3::new(4.0, 4.0, 0.0),
                Vec3::new(0.0, 4.0, 0.0),
                Vec3::new(1.0, 1.0, 4.0),
            ],
            indices: vec![[0, 1, 4], [1, 2, 4], [2, 3, 4], [3, 0, 4]],
            ..Mesh::new()
        };
        let smooth = smooth_mesh(&input, 0.5, 2, [false, false, true], true).unwrap();
        assert_eq!(&smooth.positions[..4], &input.positions[..4]);
        assert_eq!(smooth.positions[4], Vec3::new(1.0, 1.0, 1.0));
        assert_eq!(smooth.indices, input.indices);
    }

    #[test]
    fn smooths_coincident_vertices_without_opening_closed_mesh_seams() {
        let input = Mesh::box_mesh(&crate::Plane::world_xy(), 2.0, 2.0, 2.0);
        let smooth = smooth_mesh(&input, 0.2, 1, [true; 3], true).unwrap();
        assert_eq!(smooth.vertex_count(), input.vertex_count());
        assert_eq!(smooth.indices, input.indices);
        assert!(smooth.volume() < input.volume());
        assert!(smooth.volume() > 0.0);
        validate_closed(&smooth, 1e-7).unwrap();
    }
}
