//! Orthographic feature curves with depth clipping against triangle faces.

use super::{edges::feature_segments, tolerance_valid, welded_mesh, Weld, MAX_FRAGMENTS};
use crate::{BBox, Curve, Mesh, Plane, Vec3};
use std::collections::BTreeSet;

const MAX_TRIANGLES: usize = 12_000;
const MAX_EDGE_FACE_PAIRS: usize = 12_000_000;

fn flat(p: Vec3) -> Vec3 {
    Vec3::new(p.x, p.y, 0.0)
}

fn cross_xy(a: Vec3, b: Vec3) -> f64 {
    a.x * b.y - a.y * b.x
}

struct ProjectedFace {
    origin: Vec3,
    edge_u: Vec3,
    edge_v: Vec3,
    inverse_area: f64,
    bounds: BBox,
}

impl ProjectedFace {
    fn new(points: [Vec3; 3], tolerance: f64) -> Option<Self> {
        let [origin, b, c] = points;
        let edge_u = b - origin;
        let edge_v = c - origin;
        let area = cross_xy(edge_u, edge_v);
        let longest = [edge_u, edge_v, c - b]
            .into_iter()
            .map(|edge| flat(edge).length())
            .fold(0.0, f64::max);
        (area.abs() > tolerance * longest).then(|| Self {
            origin,
            edge_u,
            edge_v,
            inverse_area: area.recip(),
            bounds: BBox::from_points(&points),
        })
    }

    fn depth_constraints(&self, p: Vec3, tolerance: f64) -> [f64; 4] {
        let relative = p - self.origin;
        let u = cross_xy(relative, self.edge_v) * self.inverse_area;
        let v = cross_xy(self.edge_u, relative) * self.inverse_area;
        let separation = u * self.edge_u.z + v * self.edge_v.z - relative.z;
        [u, v, 1.0 - u - v, separation - tolerance]
    }

    fn hidden_interval(
        &self,
        segment: [Vec3; 2],
        bounds: BBox,
        tolerance: f64,
    ) -> Option<[f64; 2]> {
        if bounds.min.x > self.bounds.max.x
            || self.bounds.min.x > bounds.max.x
            || bounds.min.y > self.bounds.max.y
            || self.bounds.min.y > bounds.max.y
            || self.bounds.max.z <= bounds.min.z + tolerance
        {
            return None;
        }
        let [a, b] = segment.map(|p| self.depth_constraints(p, tolerance));
        if a[3] <= 0.0 && b[3] <= 0.0 {
            return None;
        }
        // All four constraints vary linearly along the segment. Clip to the
        // face footprint and keep the part that is farther from the viewer.
        let [mut start, mut end] = [0.0_f64, 1.0_f64];
        for (at_start, at_end) in a.into_iter().zip(b) {
            if at_start < 0.0 {
                if at_end <= 0.0 {
                    return None;
                }
                start = start.max(at_start / (at_start - at_end));
            } else if at_end < 0.0 {
                end = end.min(at_start / (at_start - at_end));
            }
        }
        (end > start).then_some([start, end])
    }
}

fn visible_intervals(hidden: &mut [[f64; 2]], minimum: f64) -> impl Iterator<Item = [f64; 2]> + '_ {
    hidden.sort_unstable_by(|a, b| a[0].total_cmp(&b[0]));
    let mut covered_end = 0.0_f64;
    hidden
        .iter()
        .copied()
        .chain([[1.0, 1.0]])
        .filter_map(move |[start, end]| {
            let gap = [covered_end, start];
            covered_end = covered_end.max(end);
            (gap[1] - gap[0] > minimum).then_some(gap)
        })
}

/// Project visible boundaries, creases, and silhouettes along the plane normal
/// to world XY. The returned lines keep scale and accept an XY drawing offset.
pub fn mesh_make_2d(
    meshes: &[&Mesh],
    plane: Plane,
    offset: Vec3,
    tolerance: f64,
) -> Result<Vec<Curve>, String> {
    tolerance_valid(tolerance)?;
    if !plane.origin.is_finite()
        || !plane.x_axis.is_finite()
        || !plane.y_axis.is_finite()
        || (plane.x_axis.length() - 1.0).abs() > 1e-8
        || (plane.y_axis.length() - 1.0).abs() > 1e-8
        || plane.x_axis.dot(plane.y_axis).abs() > 1e-8
        || !offset.is_finite()
        || offset.z != 0.0
    {
        return Err("Make2D needs an orthonormal drawing plane and a finite XY offset".into());
    }
    if meshes.is_empty()
        || meshes
            .iter()
            .map(|mesh| mesh.indices.len())
            .fold(0, usize::saturating_add)
            > MAX_TRIANGLES
    {
        return Err(format!(
            "Make2D needs meshes totaling up to {MAX_TRIANGLES} triangles"
        ));
    }
    let normal = plane.normal();
    let project = |point: Vec3| {
        let relative = point - plane.origin;
        Vec3::new(
            relative.dot(plane.x_axis),
            relative.dot(plane.y_axis),
            relative.dot(normal),
        )
    };
    let mut segments = Vec::new();
    let mut faces = Vec::new();
    for input in meshes {
        let mesh = welded_mesh(input, tolerance, false, MAX_TRIANGLES)?;
        let projected: Vec<_> = mesh.positions.iter().copied().map(project).collect();
        if projected.iter().any(|point| !point.is_finite()) {
            return Err("Make2D projection contains non-finite coordinates".into());
        }
        segments.extend(
            feature_segments(&mesh, false, Some(normal))
                .into_iter()
                .map(|segment| segment.map(project))
                .filter(|[a, b]| flat(*b - *a).length() > tolerance),
        );
        faces.extend(mesh.indices.iter().filter_map(|indices| {
            ProjectedFace::new(indices.map(|id| projected[id as usize]), tolerance)
        }));
    }
    if segments.len().saturating_mul(faces.len()) > MAX_EDGE_FACE_PAIRS {
        return Err("Make2D exceeded the visibility work limit. Reduce mesh resolution.".into());
    }

    let mut visible = BTreeSet::new();
    let mut points = Weld::new(tolerance);
    let mut hidden = Vec::new();
    for [a, b] in segments {
        let bounds = BBox::from_points(&[a, b]);
        hidden.extend(
            faces
                .iter()
                .filter_map(|face| face.hidden_interval([a, b], bounds, tolerance)),
        );
        let minimum = tolerance / flat(b - a).length();
        for [start, end] in visible_intervals(&mut hidden, minimum) {
            let from = points.add(flat(a.lerp(b, start)) + offset)?;
            let to = points.add(flat(a.lerp(b, end)) + offset)?;
            if from != to {
                visible.insert((from.min(to), from.max(to)));
            }
            if visible.len() > MAX_FRAGMENTS {
                return Err("Make2D drawing has too many curve segments".into());
            }
        }
        hidden.clear();
    }
    Ok(visible
        .into_iter()
        .map(|(a, b)| Curve::Line {
            a: points.points[a as usize],
            b: points.points[b as usize],
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_keeps_four_outline_edges_and_skips_triangulation() {
        let mesh = Mesh::box_mesh(&Plane::world_xy(), 2.0, 3.0, 4.0);
        let lines = mesh_make_2d(&[&mesh], Plane::world_xy(), Vec3::X * 10.0, 1e-7).unwrap();
        assert_eq!(lines.len(), 4);
        assert!((lines.iter().map(Curve::length).sum::<f64>() - 10.0).abs() < 1e-12);
        assert!(lines.iter().all(|line| {
            let bounds = line.bbox();
            bounds.min.z == 0.0 && bounds.max.z == 0.0 && bounds.min.x >= 10.0
        }));
    }

    #[test]
    fn overlapping_meshes_clip_a_rear_edge_at_both_sides_of_an_occluder() {
        let panel = |origin, width, height| Mesh {
            positions: [
                Vec3::ZERO,
                Vec3::X * width,
                Vec3::new(width, height, 0.0),
                Vec3::Y * height,
            ]
            .map(|point| origin + point)
            .to_vec(),
            indices: vec![[0, 1, 2], [0, 2, 3]],
            normals: vec![],
        };
        let rear = panel(Vec3::ZERO, 6.0, 2.0);
        let front = panel(Vec3::new(2.0, -1.0, 1.0), 2.0, 2.0);
        let lines = mesh_make_2d(&[&rear, &front], Plane::world_xy(), Vec3::ZERO, 1e-7).unwrap();
        let mut bottom = lines
            .iter()
            .filter_map(|line| {
                let bounds = line.bbox();
                (bounds.min.y == 0.0 && bounds.max.y == 0.0).then_some([bounds.min.x, bounds.max.x])
            })
            .collect::<Vec<_>>();
        bottom.sort_unstable_by(|a, b| a[0].total_cmp(&b[0]));
        assert_eq!(bottom, [[0.0, 2.0], [4.0, 6.0]]);
    }

    #[test]
    fn tilted_faces_use_interpolated_depth_for_occlusion() {
        let face = ProjectedFace::new(
            [
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 2.0),
                Vec3::new(0.0, 2.0, 0.0),
            ],
            1e-8,
        )
        .unwrap();
        let segment = [Vec3::new(0.0, 0.5, 1.0), Vec3::new(2.0, 0.5, 1.0)];
        let hidden = face
            .hidden_interval(segment, BBox::from_points(&segment), 1e-8)
            .unwrap();
        assert!((hidden[0] - 0.5).abs() < 1e-8);
        assert!((hidden[1] - 0.75).abs() < 1e-12);
    }
}
