//! Plane sections of triangulated meshes, with welded vertex identities.

use super::{tolerance_valid, welded_mesh};
use crate::{Curve, Mesh, Plane, Vec3};
use std::collections::{BTreeMap, BTreeSet};

pub(super) const MAX_TRIANGLES: usize = 8192;
const MAX_CONTOURS: usize = 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
enum Cut {
    Vertex(u32),
    Edge(u32, u32),
}

type Segment = (Cut, Cut);

fn ordered<T: Ord + Copy>(a: T, b: T) -> (T, T) {
    (a.min(b), a.max(b))
}

/// An indexed mesh prepared for a plane or a family of parallel planes.
pub struct MeshSections {
    mesh: Mesh,
    tolerance: f64,
}

impl MeshSections {
    pub fn new(mesh: &Mesh, tolerance: f64) -> Result<Self, String> {
        tolerance_valid(tolerance)?;
        let mesh = welded_mesh(mesh, tolerance, false, MAX_TRIANGLES)?;
        Ok(Self { mesh, tolerance })
    }

    /// Intersect a plane with the mesh. Coplanar faces contribute their
    /// perimeter, while shared interior triangle edges are suppressed.
    pub fn section(&self, plane: &Plane) -> Result<Vec<Curve>, String> {
        let normal = plane.normal();
        if !plane.origin.is_finite() || !normal.is_finite() || normal == Vec3::ZERO {
            return Err("Provide a valid section plane.".into());
        }
        let distance: Vec<_> = self
            .mesh
            .positions
            .iter()
            .map(|&point| (point - plane.origin).dot(normal))
            .collect();
        if distance.iter().any(|value| !value.is_finite()) {
            return Err("Section plane distances exceed the supported range.".into());
        }
        let side: Vec<_> = distance
            .iter()
            .map(|&d| {
                if d > self.tolerance {
                    1_i8
                } else if d < -self.tolerance {
                    -1
                } else {
                    0
                }
            })
            .collect();
        let mut coplanar = BTreeMap::<(u32, u32), usize>::new();
        let mut segments = BTreeSet::<Segment>::new();
        for &[a, b, c] in &self.mesh.indices {
            let edges = [(a, b), (b, c), (c, a)];
            if [a, b, c].iter().all(|&id| side[id as usize] == 0) {
                for (from, to) in edges {
                    *coplanar.entry(ordered(from, to)).or_default() += 1;
                }
                continue;
            }
            let cuts = edges.map(|(from, to)| {
                let (from_side, to_side) = (side[from as usize], side[to as usize]);
                if from_side == 0 {
                    Some(Cut::Vertex(from))
                } else if from_side * to_side < 0 {
                    let (a, b) = ordered(from, to);
                    Some(Cut::Edge(a, b))
                } else {
                    None
                }
            });
            let mut cuts = cuts.into_iter().flatten();
            if let (Some(a), Some(b)) = (cuts.next(), cuts.next()) {
                segments.insert(ordered(a, b));
            }
        }
        for ((a, b), uses) in coplanar {
            if uses == 1 {
                segments.insert(ordered(Cut::Vertex(a), Cut::Vertex(b)));
            }
        }
        let position = |cut| {
            let point = match cut {
                Cut::Vertex(v) => self.mesh.positions[v as usize],
                Cut::Edge(a, b) => {
                    let da = distance[a as usize];
                    let db = distance[b as usize];
                    self.mesh.positions[a as usize].lerp(
                        self.mesh.positions[b as usize],
                        (da * 0.5) / (da * 0.5 - db * 0.5),
                    )
                }
            };
            point - normal * (point - plane.origin).dot(normal)
        };
        segments.retain(|&(a, b)| position(a).distance(position(b)) > self.tolerance);
        Ok(trace_curves(segments, position))
    }

    /// Intersect parallel planes separated by spacing, anchored at the
    /// supplied plane. Only planes within the mesh range are generated.
    pub fn contours(&self, plane: &Plane, spacing: f64) -> Result<Vec<Curve>, String> {
        if !spacing.is_finite() || spacing <= self.tolerance {
            return Err("Contour spacing must be greater than the model tolerance.".into());
        }
        let normal = plane.normal();
        if !plane.origin.is_finite() || !normal.is_finite() || normal == Vec3::ZERO {
            return Err("Provide a valid base contour plane.".into());
        }
        let (min, max) = self
            .mesh
            .positions
            .iter()
            .map(|&point| (point - plane.origin).dot(normal))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), value| {
                (min.min(value), max.max(value))
            });
        let first = ((min - self.tolerance) / spacing).ceil();
        let last = ((max + self.tolerance) / spacing).floor();
        let count = (last - first + 1.0).max(0.0);
        if !first.is_finite() || !last.is_finite() || count > MAX_CONTOURS as f64 {
            return Err(format!(
                "Contour exceeds the limit of {MAX_CONTOURS} planes. Increase spacing."
            ));
        }
        let mut output = Vec::new();
        for i in 0..count as usize {
            let location = plane.origin + normal * ((first + i as f64) * spacing);
            output.extend(self.section(&Plane {
                origin: location,
                ..*plane
            })?);
        }
        Ok(output)
    }
}

pub(super) fn trace_curves<K: Copy + Ord>(
    mut segments: BTreeSet<(K, K)>,
    position: impl Fn(K) -> Vec3,
) -> Vec<Curve> {
    let mut adjacency = BTreeMap::<K, Vec<K>>::new();
    for &(a, b) in &segments {
        adjacency.entry(a).or_default().push(b);
        adjacency.entry(b).or_default().push(a);
    }
    let mut paths = Vec::new();
    for (&start, neighbors) in &adjacency {
        if neighbors.len() == 2 {
            continue;
        }
        for &next in neighbors {
            if segments.contains(&ordered(start, next)) {
                paths.push(walk(start, next, &adjacency, &mut segments));
            }
        }
    }
    while let Some(&(start, next)) = segments.first() {
        paths.push(walk(start, next, &adjacency, &mut segments));
    }
    paths
        .into_iter()
        .map(|(path, closed)| Curve::Polyline {
            points: path.into_iter().map(&position).collect(),
            closed,
        })
        .collect()
}

fn walk<K: Copy + Ord>(
    start: K,
    next: K,
    adjacency: &BTreeMap<K, Vec<K>>,
    segments: &mut BTreeSet<(K, K)>,
) -> (Vec<K>, bool) {
    let mut path = vec![start];
    let (mut previous, mut current) = (start, next);
    loop {
        segments.remove(&ordered(previous, current));
        if current == start {
            return (path, true);
        }
        path.push(current);
        let neighbors = &adjacency[&current];
        if neighbors.len() != 2 {
            return (path, false);
        }
        let Some(&next) = neighbors
            .iter()
            .find(|&&next| segments.contains(&ordered(current, next)))
        else {
            return (path, false);
        };
        previous = current;
        current = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn box_at(origin: Vec3) -> Mesh {
        Mesh::box_mesh(&Plane::world_xy_at(origin), 2.0, 2.0, 2.0)
    }

    #[test]
    fn section_welds_split_faces_and_suppresses_coplanar_diagonals() {
        let sections = MeshSections::new(&box_at(Vec3::ZERO), 1e-7).unwrap();
        for (z, point_count) in [(0.0, 4), (1.0, 8), (2.0, 4)] {
            let plane = Plane::world_xy_at(Vec3::new(0.0, 0.0, z));
            let curves = sections.section(&plane).unwrap();
            let [Curve::Polyline { points, closed }] = curves.as_slice() else {
                panic!("expected one polyline at z={z}, got {curves:?}");
            };
            assert!(*closed);
            assert_eq!(points.len(), point_count);
            assert!(points.iter().all(|point| (point.z - z).abs() < 1e-12));
            assert!((curves[0].length() - 8.0).abs() < 1e-12);
        }
        assert!(sections
            .section(&Plane::world_xy_at(Vec3::Z * 3.0))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn section_keeps_open_and_disconnected_paths() {
        let mut mesh = Mesh {
            positions: vec![Vec3::ZERO, Vec3::X, Vec3::X + Vec3::Z, Vec3::Z],
            indices: vec![[0, 1, 2], [0, 2, 3]],
            normals: Vec::new(),
        };
        mesh.append(&box_at(Vec3::X * 3.0));
        let sections = MeshSections::new(&mesh, 1e-7).unwrap();
        let curves = sections
            .section(&Plane::world_xy_at(Vec3::Z * 0.5))
            .unwrap();
        assert_eq!(curves.len(), 2);
        for (curve, (closed, length)) in curves.iter().zip([(false, 1.0), (true, 8.0)]) {
            let Curve::Polyline { closed: actual, .. } = curve else {
                panic!("expected polyline");
            };
            assert_eq!(*actual, closed);
            assert!((curve.length() - length).abs() < 1e-12);
        }
    }

    #[test]
    fn contours_respect_base_plane_and_spacing_on_both_sides() {
        let sections = MeshSections::new(&box_at(Vec3::ZERO), 1e-7).unwrap();
        let plane = Plane::from_normal(Vec3::X * 1.25, Vec3::X);
        let curves = sections.contours(&plane, 0.5).unwrap();
        assert_eq!(curves.len(), 4);
        for (curve, x) in curves.iter().zip([0.25, 0.75, 1.25, 1.75]) {
            let Curve::Polyline { points, closed } = curve else {
                panic!("expected polyline");
            };
            assert!(*closed);
            assert!(points.iter().all(|point| (point.x - x).abs() < 1e-12));
        }
        assert!(sections.contours(&plane, 0.01).is_err());
        assert!(sections.contours(&plane, 0.0).is_err());
    }
}
