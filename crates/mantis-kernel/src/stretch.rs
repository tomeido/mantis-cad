use crate::{
    mesh_deform::{validate_mesh, MAX_FACES, MAX_VERTICES},
    Mat4, Mesh, Vec3,
};
use std::collections::BTreeMap;

const SIZE_ERROR: &str = "Stretch exceeds the mesh size limit. Reduce the mesh size first.";

struct StretchAxis {
    origin: Vec3,
    direction: Vec3,
    length: f64,
    factor: f64,
}

impl StretchAxis {
    fn new(start: Vec3, end: Vec3, amount: f64, absolute_length: bool) -> Result<Self, String> {
        let delta = end - start;
        let length = delta.length();
        if !start.is_finite()
            || !end.is_finite()
            || !length.is_finite()
            || length <= crate::math::EPS
        {
            return Err("Stretch needs two distinct, finite axis points.".into());
        }
        if !amount.is_finite() || amount <= 0.0 {
            return Err("Stretch factor or new length must be positive and finite.".into());
        }
        let factor = if absolute_length {
            amount / length
        } else {
            amount
        };
        let new_length = length * factor;
        if !new_length.is_finite() || new_length <= crate::math::EPS {
            return Err("Stretch exceeds the supported length range.".into());
        }
        Ok(Self {
            origin: start,
            direction: delta / length,
            length,
            factor,
        })
    }

    fn station(&self, point: Vec3) -> Result<f64, String> {
        let station = (point - self.origin).dot(self.direction);
        if station.is_finite() {
            return Ok(station);
        }
        Err("Stretch exceeds the supported coordinate range.".into())
    }

    fn displacement(&self, station: f64) -> Vec3 {
        let active = station.clamp(0.0, self.length);
        self.direction * active.mul_add(self.factor, -active)
    }
}

/// Stretch the interval between two planes and translate the geometry beyond
/// the far plane. Splitting the surface at both planes preserves the two ends
/// exactly, including on a coarse mesh with edges crossing the entire interval.
pub fn stretch_mesh(
    mesh: &Mesh,
    start: Vec3,
    end: Vec3,
    amount: f64,
    absolute_length: bool,
    rigid: bool,
) -> Result<Mesh, String> {
    let axis = StretchAxis::new(start, end, amount, absolute_length)?;
    validate_mesh(mesh, "Stretch", SIZE_ERROR)?;
    if axis.factor == 1.0 {
        return Ok(mesh.clone());
    }
    if rigid {
        let bounds = mesh.bbox();
        if bounds.is_empty() {
            return Err("Stretch needs a mesh with vertices.".into());
        }
        let displacement = axis.displacement(axis.station(bounds.center())?);
        let result = mesh.transformed(&Mat4::translation(displacement));
        validate_mesh(&result, "Stretch", SIZE_ERROR)?;
        return Ok(result);
    }
    let mut vertices = mesh
        .positions
        .iter()
        .map(|&point| axis.station(point).map(|station| (point, station)))
        .collect::<Result<Vec<_>, _>>()?;
    let mut indices = mesh.indices.clone();
    for station in [0.0, axis.length] {
        indices = split_faces(&mut vertices, &indices, station)?;
    }
    let positions = vertices
        .into_iter()
        .map(|(point, station)| point + axis.displacement(station))
        .collect();
    let mut result = Mesh {
        positions,
        indices,
        normals: Vec::new(),
    };
    validate_mesh(&result, "Stretch", SIZE_ERROR)?;
    result.recompute_normals();
    Ok(result)
}

fn split_faces(
    vertices: &mut Vec<(Vec3, f64)>,
    triangles: &[[u32; 3]],
    cut: f64,
) -> Result<Vec<[u32; 3]>, String> {
    let mut output = Vec::with_capacity(triangles.len());
    let mut cuts = BTreeMap::new();
    for &[a, b, c] in triangles {
        let axial = [a, b, c].map(|index| vertices[index as usize].1);
        if axial.iter().all(|&s| s <= cut) || axial.iter().all(|&s| s >= cut) {
            output.push([a, b, c]);
            continue;
        }
        let mut negative = Vec::with_capacity(4);
        let mut positive = Vec::with_capacity(4);
        for (from, to) in [(a, b), (b, c), (c, a)] {
            let first = vertices[from as usize].1;
            let last = vertices[to as usize].1;
            if first <= cut {
                negative.push(from);
            }
            if first >= cut {
                positive.push(from);
            }
            if (first < cut && cut < last) || (last < cut && cut < first) {
                let pair = (from.min(to), from.max(to));
                let index = if let Some(&index) = cuts.get(&pair) {
                    index
                } else {
                    if vertices.len() == MAX_VERTICES {
                        return Err(SIZE_ERROR.into());
                    }
                    let (a, a_station) = vertices[pair.0 as usize];
                    let (b, b_station) = vertices[pair.1 as usize];
                    let fraction = (cut - a_station) / (b_station - a_station);
                    let index = vertices.len() as u32;
                    vertices.push((a.lerp(b, fraction), cut));
                    cuts.insert(pair, index);
                    index
                };
                negative.push(index);
                positive.push(index);
            }
        }
        for side in [negative, positive] {
            for edge in side[1..].windows(2) {
                output.push([side[0], edge[0], edge[1]]);
            }
        }
        if output.len() > MAX_FACES {
            return Err(SIZE_ERROR.into());
        }
    }
    if output.len() > MAX_FACES {
        return Err(SIZE_ERROR.into());
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{solid::check_mesh_topology, Plane};

    #[test]
    fn stretch_splits_at_both_stations_without_opening_the_mesh() {
        let mesh = Mesh::box_mesh(&Plane::world_xy(), 1.0, 1.0, 4.0);
        let result = stretch_mesh(&mesh, Vec3::Z, Vec3::Z * 3.0, 2.0, false, false).unwrap();
        for height in [0.0, 1.0, 5.0, 6.0] {
            for corner in [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::X + Vec3::Y] {
                let expected = corner + Vec3::Z * height;
                assert!(result.positions.iter().any(|p| p.distance(expected) < 1e-9));
            }
        }
        let topology = check_mesh_topology(&result, 1e-8).unwrap();
        assert_eq!(topology.boundary_edges, 0);
        assert!(!topology.has_integrity_issues(), "{topology:?}");
        assert!((result.volume() - 6.0).abs() < 1e-9);
    }

    #[test]
    fn stretch_allows_an_absolute_length_and_rigid_translation() {
        let mesh = Mesh::box_mesh(&Plane::world_xy(), 1.0, 1.0, 4.0);
        let compressed = stretch_mesh(&mesh, Vec3::Z, Vec3::Z * 3.0, 1.0, true, false).unwrap();
        assert!((compressed.bbox().max.z - 3.0).abs() < 1e-9);
        assert!((compressed.volume() - 3.0).abs() < 1e-9);
        let moved = stretch_mesh(&mesh, Vec3::Z, Vec3::Z * 3.0, 4.0, true, true).unwrap();
        assert_eq!(moved.indices, mesh.indices);
        assert!((moved.bbox().min.z - 1.0).abs() < 1e-9);
        assert!((moved.bbox().max.z - 5.0).abs() < 1e-9);
        assert!(stretch_mesh(&mesh, Vec3::Z, Vec3::Z, 2.0, false, false).is_err());
        assert!(stretch_mesh(&mesh, Vec3::ZERO, Vec3::Z, 0.0, false, false).is_err());
    }
}
