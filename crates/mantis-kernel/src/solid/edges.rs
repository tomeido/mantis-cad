//! Welded mesh edges as standalone editable curves.

use super::{
    sections::{trace_curves, MAX_TRIANGLES},
    tolerance_valid, welded_mesh,
};
use crate::{Curve, Mesh, Vec3};
use std::collections::BTreeMap;

#[derive(Default)]
struct EdgeUses {
    faces: usize,
    first_normal: Vec3,
    second_normal: Vec3,
}

type Edge = (u32, u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeshEdgeKind {
    All,
    Naked,
    NonManifold,
}

fn index_edges(mesh: &Mesh) -> BTreeMap<Edge, EdgeUses> {
    let mut edges = BTreeMap::<Edge, EdgeUses>::new();
    for &[a, b, c] in &mesh.indices {
        let [pa, pb, pc] = [a, b, c].map(|i| mesh.positions[i as usize]);
        let normal = (pb - pa).cross(pc - pa);
        let normal = normal / normal.length();
        for (from, to) in [(a, b), (b, c), (c, a)] {
            let edge = edges.entry((from.min(to), from.max(to))).or_default();
            if edge.faces == 0 {
                edge.first_normal = normal;
            } else if edge.faces == 1 {
                edge.second_normal = normal;
            }
            edge.faces += 1;
        }
    }
    edges
}

/// Return welded triangle edges by number of adjacent faces.
pub fn mesh_edge_segments(
    mesh: &Mesh,
    kind: MeshEdgeKind,
    tolerance: f64,
) -> Result<Vec<[Vec3; 2]>, String> {
    tolerance_valid(tolerance)?;
    let mesh = welded_mesh(mesh, tolerance, false, MAX_TRIANGLES)?;
    Ok(index_edges(&mesh)
        .into_iter()
        .filter(|(_, uses)| match kind {
            MeshEdgeKind::All => true,
            MeshEdgeKind::Naked => uses.faces == 1,
            MeshEdgeKind::NonManifold => uses.faces > 2,
        })
        .map(|((a, b), _)| [mesh.positions[a as usize], mesh.positions[b as usize]])
        .collect())
}

/// Trace mesh edges with exactly one incident face. Separate loops or
/// ambiguous branches remain separate curves.
pub fn mesh_border(mesh: &Mesh, tolerance: f64) -> Result<Vec<Curve>, String> {
    tolerance_valid(tolerance)?;
    let mesh = welded_mesh(mesh, tolerance, false, MAX_TRIANGLES)?;
    let edges = index_edges(&mesh)
        .into_iter()
        .filter(|(_, uses)| uses.faces == 1)
        .map(|(edge, _)| edge)
        .collect();
    Ok(trace_curves(edges, |vertex| {
        mesh.positions[vertex as usize]
    }))
}

/// Emit each welded edge once. The default feature view keeps boundaries,
/// creases, and nonmanifold edges and omits nearly coplanar triangle edges.
pub fn mesh_wireframe(mesh: &Mesh, all_edges: bool, tolerance: f64) -> Result<Vec<Curve>, String> {
    tolerance_valid(tolerance)?;
    let mesh = welded_mesh(mesh, tolerance, false, MAX_TRIANGLES)?;
    Ok(feature_segments(&mesh, all_edges, None)
        .into_iter()
        .map(|[a, b]| Curve::Line { a, b })
        .collect())
}

#[derive(Clone, Copy)]
pub(super) enum EdgeObserver {
    Direction(Vec3),
    Eye(Vec3),
}

pub(super) fn feature_segments(
    mesh: &Mesh,
    all_edges: bool,
    observer: Option<EdgeObserver>,
) -> Vec<[Vec3; 2]> {
    let smooth_dot = 1.0_f64.to_radians().cos();
    index_edges(mesh)
        .into_iter()
        .filter_map(|((a, b), uses)| {
            let segment = [mesh.positions[a as usize], mesh.positions[b as usize]];
            let dot = uses.first_normal.dot(uses.second_normal);
            let feature = all_edges
                || uses.faces != 2
                || dot.abs() < smooth_dot
                || observer.is_some_and(|observer| {
                    let direction = match observer {
                        EdgeObserver::Direction(direction) => direction,
                        EdgeObserver::Eye(eye) => {
                            (eye - segment[0].lerp(segment[1], 0.5)).normalized()
                        }
                    };
                    let first = uses.first_normal.dot(direction);
                    let second = uses.second_normal.dot(direction) * dot.signum();
                    first * second < -1e-20
                });
            feature.then_some(segment)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Plane;

    #[test]
    fn edge_display_finds_boundaries_and_edges_shared_by_three_faces() {
        let mut mesh = Mesh::box_mesh(&Plane::world_xy(), 2.0, 3.0, 4.0);
        assert_eq!(
            mesh_edge_segments(&mesh, MeshEdgeKind::All, 1e-7)
                .unwrap()
                .len(),
            18
        );
        assert!(mesh_edge_segments(&mesh, MeshEdgeKind::Naked, 1e-7)
            .unwrap()
            .is_empty());
        mesh.indices.drain(..2);
        let naked = mesh_edge_segments(&mesh, MeshEdgeKind::Naked, 1e-7).unwrap();
        assert_eq!(naked.len(), 4);
        assert!(naked.iter().flatten().all(|point| point.z == 0.0));

        let junction = Mesh {
            positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z, -Vec3::Y],
            indices: vec![[0, 1, 2], [0, 1, 3], [0, 1, 4]],
            normals: Vec::new(),
        };
        assert_eq!(
            mesh_edge_segments(&junction, MeshEdgeKind::NonManifold, 1e-7).unwrap(),
            vec![[Vec3::ZERO, Vec3::X]]
        );
    }

    #[test]
    fn border_keeps_the_two_loops_of_an_open_tube() {
        let mut mesh = Mesh::box_mesh(&Plane::world_xy(), 2.0, 3.0, 4.0);
        assert!(mesh_border(&mesh, 1e-7).unwrap().is_empty());
        mesh.indices.drain(..4);
        let curves = mesh_border(&mesh, 1e-7).unwrap();
        assert_eq!(curves.len(), 2);
        let mut heights = Vec::new();
        for curve in curves {
            let Curve::Polyline { points, closed } = &curve else {
                panic!("expected rectangular boundary");
            };
            assert!(*closed);
            assert_eq!(points.len(), 4);
            assert!((curve.length() - 10.0).abs() < 1e-12);
            let z = points[0].z;
            assert!(points.iter().all(|point| (point.z - z).abs() < 1e-12));
            heights.push(z);
        }
        heights.sort_by(f64::total_cmp);
        assert_eq!(heights, [0.0, 4.0]);
    }

    #[test]
    fn wireframe_welds_hard_normals_and_skips_flat_diagonals_by_default() {
        let mesh = Mesh::box_mesh(&Plane::world_xy(), 2.0, 3.0, 4.0);
        let features = mesh_wireframe(&mesh, false, 1e-7).unwrap();
        assert_eq!(features.len(), 12);
        assert!(features
            .iter()
            .all(|edge| [2.0, 3.0, 4.0].contains(&edge.length())));
        let all_edges = mesh_wireframe(&mesh, true, 1e-7).unwrap();
        assert_eq!(all_edges.len(), 18);
    }

    #[test]
    fn wireframe_omits_coplanar_diagonals_at_small_scale() {
        let size = 1e-5;
        let mesh = Mesh {
            positions: vec![
                Vec3::ZERO,
                Vec3::X * size,
                (Vec3::X + Vec3::Y) * size,
                Vec3::Y * size,
            ],
            indices: vec![[0, 1, 2], [0, 2, 3]],
            normals: Vec::new(),
        };
        assert_eq!(mesh_wireframe(&mesh, false, 1e-7).unwrap().len(), 4);
        assert_eq!(mesh_wireframe(&mesh, true, 1e-7).unwrap().len(), 5);
    }
}
