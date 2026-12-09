use super::{mesh_parts::mesh_from_faces, MAX_COORDINATE, MAX_WORK};
use crate::{Mesh, Vec3};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

const MAX_TRIANGLES: usize = 32_768;

#[derive(Clone, Copy, Default)]
struct Quadric([f64; 10]);

impl Quadric {
    fn add_plane(&mut self, normal: Vec3, distance: f64) {
        let [x, y, z] = [normal.x, normal.y, normal.z];
        let terms = [
            x * x,
            x * y,
            x * z,
            x * distance,
            y * y,
            y * z,
            y * distance,
            z * z,
            z * distance,
            distance * distance,
        ];
        for (sum, term) in self.0.iter_mut().zip(terms) {
            *sum += term;
        }
    }

    fn plus(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] + other.0[i]))
    }

    fn error(self, point: Vec3) -> f64 {
        let [a, b, c, d, e, f, g, h, i, j] = self.0;
        let [x, y, z] = [point.x, point.y, point.z];
        (a * x * x
            + e * y * y
            + h * z * z
            + j
            + 2.0 * (b * x * y + c * x * z + d * x + f * y * z + g * y + i * z))
            .max(0.0)
    }
}

#[derive(Default)]
struct Vertex {
    faces: BTreeSet<usize>,
    quadric: Quadric,
    normal: Option<Vec3>,
    locked: bool,
    generation: usize,
}

struct Collapse {
    edge: [u32; 2],
    generations: [usize; 2],
    point: Vec3,
    error: f64,
    length: f64,
}

impl Ord for Collapse {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .error
            .total_cmp(&self.error)
            .then_with(|| other.length.total_cmp(&self.length))
            .then_with(|| other.edge.cmp(&self.edge))
            .then_with(|| other.generations.cmp(&self.generations))
    }
}

impl PartialOrd for Collapse {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Collapse {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Collapse {}

fn triangle_edges([a, b, c]: [u32; 3]) -> [(u32, u32); 3] {
    [(a, b), (b, c), (c, a)]
}

fn sorted_face(mut face: [u32; 3]) -> [u32; 3] {
    face.sort_unstable();
    face
}

fn face_normal([a, b, c]: [Vec3; 3]) -> Option<Vec3> {
    let normal = (b - a).cross(c - a);
    let length = normal.x.hypot(normal.y).hypot(normal.z);
    (length > 0.0).then(|| normal / length)
}

struct Simplifier {
    vertices: Vec<Vertex>,
    faces: Vec<Option<[u32; 3]>>,
    positions: Vec<Vec3>,
    queue: BinaryHeap<Collapse>,
    origin: Vec3,
}

impl Simplifier {
    fn new(mesh: &Mesh, planar_only: bool) -> Result<Self, String> {
        let origin = mesh.positions.first().copied().unwrap_or(Vec3::ZERO);
        let mut simplifier = Self {
            vertices: mesh.positions.iter().map(|_| Vertex::default()).collect(),
            faces: mesh.indices.iter().copied().map(Some).collect(),
            positions: mesh.positions.clone(),
            queue: BinaryHeap::new(),
            origin,
        };
        let mut edges = BTreeMap::<_, (u8, i8)>::new();
        let mut seen = BTreeSet::new();
        for (index, &face) in mesh.indices.iter().enumerate() {
            let [Some(&a), Some(&b), Some(&c)] = face.map(|id| mesh.positions.get(id as usize))
            else {
                return Err("ReduceMesh requires valid face indices.".into());
            };
            let normal =
                face_normal([a, b, c]).ok_or("ReduceMesh requires nondegenerate faces.")?;
            if !seen.insert(sorted_face(face)) {
                return Err("ReduceMesh requires distinct faces.".into());
            }
            let distance = -normal.dot(a - origin);
            for id in face {
                let vertex = &mut simplifier.vertices[id as usize];
                vertex.faces.insert(index);
                vertex.quadric.add_plane(normal, distance);
                if planar_only {
                    let first = vertex.normal.get_or_insert(normal);
                    vertex.locked |= first.dot(normal) < 1.0 - 1e-10;
                }
            }
            for (a, b) in triangle_edges(face) {
                let usage = edges.entry([a.min(b), a.max(b)]).or_default();
                usage.0 += 1;
                usage.1 += if a < b { 1 } else { -1 };
                if usage.0 > 2 {
                    return Err("ReduceMesh requires manifold mesh edges.".into());
                }
            }
        }
        for (&[a, b], &(count, winding)) in &edges {
            if count == 1 {
                simplifier.vertices[a as usize].locked = true;
                simplifier.vertices[b as usize].locked = true;
            } else if winding != 0 {
                return Err("ReduceMesh requires consistent face winding.".into());
            }
        }
        for edge in edges.into_keys() {
            simplifier.enqueue(edge);
        }
        Ok(simplifier)
    }

    fn enqueue(&mut self, edge: [u32; 2]) {
        let [a, b] = edge.map(|id| &self.vertices[id as usize]);
        if a.locked && b.locked {
            return;
        }
        let [left, right] = edge.map(|id| self.positions[id as usize]);
        let quadric = a.quadric.plus(b.quadric);
        let error = |point| quadric.error(point - self.origin);
        let point = if a.locked {
            left
        } else if b.locked {
            right
        } else {
            [(left + right) * 0.5, left, right]
                .into_iter()
                .min_by(|&a, &b| error(a).total_cmp(&error(b)))
                .expect("three collapse positions")
        };
        self.queue.push(Collapse {
            edge,
            generations: [a.generation, b.generation],
            point,
            error: error(point),
            length: (right - left).length_sq(),
        });
    }

    fn neighbors(&self, id: u32) -> BTreeSet<u32> {
        self.vertices[id as usize]
            .faces
            .iter()
            .flat_map(|&index| self.faces[index].into_iter().flatten())
            .filter(|&neighbor| neighbor != id)
            .collect()
    }

    fn try_collapse(&mut self, collapse: Collapse, work: &mut usize) -> Option<usize> {
        let [a, b] = collapse.edge;
        let [left, right] = collapse.edge.map(|id| &self.vertices[id as usize]);
        if collapse.generations != [left.generation, right.generation] {
            return None;
        }
        let common_faces = left.faces.intersection(&right.faces).count();
        if common_faces != 2 || self.neighbors(a).intersection(&self.neighbors(b)).count() != 2 {
            return None;
        }

        let (keep, remove) = if right.locked { (b, a) } else { (a, b) };
        let mut affected = BTreeSet::new();
        let mut surviving = BTreeSet::new();
        let mut changes = Vec::new();
        for &index in left.faces.union(&right.faces) {
            let face = self.faces[index].expect("active face");
            affected.extend(face);
            if face.contains(&a) && face.contains(&b) {
                changes.push((index, face, None));
                continue;
            }
            let next = face.map(|id| if id == remove { keep } else { id });
            if !surviving.insert(sorted_face(next)) {
                return None;
            }
            let next_points = next.map(|id| {
                if id == keep {
                    collapse.point
                } else {
                    self.positions[id as usize]
                }
            });
            let normal = face_normal(face.map(|id| self.positions[id as usize]))?;
            if face_normal(next_points).is_none_or(|next| normal.dot(next) < 0.25) {
                return None;
            }
            changes.push((index, face, Some(next)));
        }

        let update_work: usize = affected
            .iter()
            .map(|&id| self.vertices[id as usize].faces.len())
            .sum();
        *work = work.checked_sub(update_work)?;
        self.positions[keep as usize] = collapse.point;
        self.vertices[keep as usize].quadric = left.quadric.plus(right.quadric);
        for (index, previous, next) in changes {
            for id in previous {
                self.vertices[id as usize].faces.remove(&index);
            }
            if let Some(face) = next {
                for id in face {
                    self.vertices[id as usize].faces.insert(index);
                }
            }
            self.faces[index] = next;
        }
        let mut edges = BTreeSet::new();
        for id in affected {
            self.vertices[id as usize].generation += 1;
            for neighbor in self.neighbors(id) {
                edges.insert([id.min(neighbor), id.max(neighbor)]);
            }
        }
        for edge in edges {
            self.enqueue(edge);
        }
        if self.queue.len() > 6 * MAX_TRIANGLES {
            let vertices = &self.vertices;
            self.queue.retain(|candidate| {
                candidate.generations == candidate.edge.map(|id| vertices[id as usize].generation)
            });
        }
        Some(common_faces)
    }
}

/// Simplify indexed triangles by contracting edges with low plane error.
/// Keep boundary vertices fixed and reject collapses that change local topology.
pub fn reduce_mesh(mesh: &Mesh, target: usize, planar_only: bool) -> Result<Mesh, String> {
    let mut count = mesh.indices.len();
    if !(1..count).contains(&target) {
        return Err(
            "ReduceMesh needs a target from 1 to one less than the current triangle count.".into(),
        );
    }
    if count > MAX_TRIANGLES || mesh.positions.len() > 3 * MAX_TRIANGLES {
        return Err(format!(
            "ReduceMesh supports up to {MAX_TRIANGLES} triangles."
        ));
    }
    if mesh
        .positions
        .iter()
        .any(|p| !p.is_finite() || p.x.abs().max(p.y.abs()).max(p.z.abs()) > MAX_COORDINATE)
    {
        return Err("ReduceMesh needs finite positions within ±1e9.".into());
    }

    let mut simplifier = Simplifier::new(mesh, planar_only)?;
    let mut remaining_work = MAX_WORK;
    while count - target >= 2 {
        let Some(collapse) = simplifier.queue.pop() else {
            break;
        };
        let [a, b] = collapse
            .edge
            .map(|id| simplifier.vertices[id as usize].faces.len());
        let work = a.saturating_add(b).max(1);
        let Some(budget) = remaining_work.checked_sub(work) else {
            break;
        };
        remaining_work = budget;
        if let Some(removed) = simplifier.try_collapse(collapse, &mut remaining_work) {
            count -= removed;
        }
    }
    if count == mesh.indices.len() {
        return Err("ReduceMesh found no edge that could be collapsed while preserving topology and boundaries.".into());
    }
    let source = Mesh {
        positions: simplifier.positions,
        ..Mesh::new()
    };
    Ok(mesh_from_faces(
        &source,
        simplifier.faces.into_iter().flatten().collect(),
        false,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solid::{check_mesh, validate_closed};

    fn patch(center_height: f64) -> Mesh {
        Mesh {
            positions: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
                Vec3::new(2.0, 2.0, 0.0),
                Vec3::new(0.0, 2.0, 0.0),
                Vec3::new(1.0, 1.0, center_height),
            ],
            indices: vec![[0, 1, 4], [1, 2, 4], [2, 3, 4], [3, 0, 4]],
            ..Mesh::new()
        }
    }

    #[test]
    fn planar_reduction_preserves_boundary_vertices_and_area() {
        let input = patch(0.0);
        let reduced = reduce_mesh(&input, 2, true).unwrap();
        assert_eq!(reduced.triangle_count(), 2);
        assert_eq!(reduced.vertex_count(), 4);
        assert!(input.positions[..4]
            .iter()
            .all(|point| reduced.positions.contains(point)));
        assert_eq!(reduced.area(), input.area());
        assert!(reduce_mesh(&patch(1.0), 2, true).is_err());
    }

    #[test]
    fn closed_reduction_preserves_winding_and_replays_deterministically() {
        let sphere = Mesh::sphere(Vec3::ZERO, 5.0, 18, 10);
        let reduced = reduce_mesh(&sphere, 162, false).unwrap();
        assert_eq!(reduced.triangle_count(), 162);
        assert_eq!(reduced, reduce_mesh(&sphere, 162, false).unwrap());
        validate_closed(&reduced, 1e-7).unwrap();
        assert!(reduced.volume() > sphere.volume() * 0.85);
        assert!(!check_mesh(&reduced, 1e-7).unwrap().has_integrity_issues());
    }
}
