//! Import binary and ASCII STL triangles as a connected mesh.

use crate::{Mesh, Vec3};
use std::collections::HashMap;

pub const MAX_STL_BYTES: usize = 64 * 1024 * 1024;
const MAX_VERTICES: usize = 500_000;
const MAX_FACETS: usize = 1_000_000;
const BINARY_HEADER_BYTES: usize = 84;
const BINARY_FACET_BYTES: usize = 50;

impl Mesh {
    /// Parse an STL file without changing its unitless coordinates. Shared
    /// positions are indexed once and facet winding defines the face direction.
    pub fn from_stl(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_STL_BYTES {
            return Err("STL file exceeds 64 MiB.".into());
        }
        let mut builder = StlMesh::default();
        let binary_facets = bytes.get(BINARY_HEADER_BYTES..);
        if let Some(facets) = binary_facets {
            let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
            if count.checked_mul(BINARY_FACET_BYTES) == Some(facets.len()) {
                if count > MAX_FACETS {
                    return Err("STL file exceeds 1,000,000 triangles.".into());
                }
                for facet in facets.chunks_exact(BINARY_FACET_BYTES) {
                    let xyz = |offset| {
                        f32::from_le_bytes(facet[offset..offset + 4].try_into().unwrap()) as f64
                    };
                    builder.add_facet(std::array::from_fn(|i| {
                        let offset = 12 + i * 12;
                        Vec3::new(xyz(offset), xyz(offset + 4), xyz(offset + 8))
                    }))?;
                }
                return builder.finish();
            }
        }

        let text = std::str::from_utf8(bytes)
            .map_err(|_| "Invalid STL. The binary triangle count does not match the file size.")?;
        import_ascii(text.trim_start_matches('\u{feff}'), &mut builder)?;
        builder.finish()
    }
}

#[derive(Default)]
struct StlMesh {
    mesh: Mesh,
    vertices: HashMap<[u64; 3], u32>,
}

impl StlMesh {
    fn add_facet(&mut self, points: [Vec3; 3]) -> Result<(), String> {
        let count = self.mesh.indices.len() + 1;
        if count > MAX_FACETS {
            return Err("STL file exceeds 1,000,000 triangles.".into());
        }
        let mut indices = [0; 3];
        for (point, index) in points.into_iter().zip(&mut indices) {
            let coordinates = [point.x, point.y, point.z];
            if !coordinates
                .iter()
                .all(|value| value.abs() <= f32::MAX as f64)
            {
                return Err(format!(
                    "STL triangle {count} has coordinates outside STL range."
                ));
            }
            // A negative zero identifies the same location as a positive zero.
            let key = coordinates.map(|value| if value == 0.0 { 0 } else { value.to_bits() });
            *index = match self.vertices.entry(key) {
                std::collections::hash_map::Entry::Occupied(entry) => *entry.get(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    let index = self.mesh.positions.len();
                    if index >= MAX_VERTICES {
                        return Err("STL file exceeds 500,000 vertices.".into());
                    }
                    entry.insert(index as u32);
                    self.mesh.positions.push(point);
                    index as u32
                }
            };
        }
        let [a, b, c] = points;
        if (b - a).cross(c - a) == Vec3::ZERO {
            return Err(format!("STL triangle {count} has zero area."));
        }
        self.mesh.indices.push(indices);
        Ok(())
    }

    fn finish(mut self) -> Result<Mesh, String> {
        if self.mesh.indices.is_empty() {
            return Err("STL file contains no triangles.".into());
        }
        self.mesh.recompute_normals();
        Ok(self.mesh)
    }
}

fn import_ascii(text: &str, builder: &mut StlMesh) -> Result<(), String> {
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    while let Some(solid) = lines.next() {
        if !solid
            .split_ascii_whitespace()
            .next()
            .is_some_and(|value| value.eq_ignore_ascii_case("solid"))
        {
            return Err("Invalid STL. Expected a binary facet table or an ASCII solid.".into());
        }
        let mut solid_ended = false;
        while let Some(line) = lines.next() {
            let mut facet = line.split_ascii_whitespace();
            let keyword = facet.next().unwrap_or_default();
            if keyword.eq_ignore_ascii_case("endsolid") {
                solid_ended = true;
                break;
            }
            if !keyword.eq_ignore_ascii_case("facet") {
                return Err("Invalid ASCII STL. Expected facet or endsolid.".into());
            }
            expect(&mut facet, "normal")?;
            read_xyz(&mut facet)?;
            expect_end(&mut facet)?;

            let mut outer = lines.next().unwrap_or_default().split_ascii_whitespace();
            expect(&mut outer, "outer")?;
            expect(&mut outer, "loop")?;
            expect_end(&mut outer)?;

            let mut points = [Vec3::ZERO; 3];
            for point in &mut points {
                let mut vertex = lines.next().unwrap_or_default().split_ascii_whitespace();
                expect(&mut vertex, "vertex")?;
                *point = read_xyz(&mut vertex)?;
                expect_end(&mut vertex)?;
            }
            for end in ["endloop", "endfacet"] {
                let mut closing = lines.next().unwrap_or_default().split_ascii_whitespace();
                expect(&mut closing, end)?;
                expect_end(&mut closing)?;
            }
            builder.add_facet(points)?;
        }
        if !solid_ended {
            return Err("ASCII STL solid is missing endsolid.".into());
        }
    }
    Ok(())
}

fn expect<'a>(tokens: &mut impl Iterator<Item = &'a str>, expected: &str) -> Result<(), String> {
    if tokens
        .next()
        .is_some_and(|token| token.eq_ignore_ascii_case(expected))
    {
        Ok(())
    } else {
        Err(format!("Invalid ASCII STL. Expected {expected}."))
    }
}

fn expect_end<'a>(tokens: &mut impl Iterator<Item = &'a str>) -> Result<(), String> {
    if tokens.next().is_none() {
        Ok(())
    } else {
        Err("Unexpected field in ASCII STL.".into())
    }
}

fn read_xyz<'a>(tokens: &mut impl Iterator<Item = &'a str>) -> Result<Vec3, String> {
    let mut coordinate = || {
        tokens
            .next()
            .and_then(|token| token.parse::<f64>().ok())
            .filter(|value| value.is_finite())
            .ok_or("ASCII STL requires finite XYZ values.")
    };
    Ok(Vec3::new(coordinate()?, coordinate()?, coordinate()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Plane;

    const ASCII: &str = "\u{feff}solid first patch\n\
        facet normal 0 0 -1\nouter loop\nvertex 0 0 0\nvertex 2 0 0\nvertex 0 1 0\n\
        endloop\nendfacet\nendsolid first patch\n\
        SOLID second patch\n\
        FACET NORMAL 0 0 0\nOUTER LOOP\nVERTEX 0 1 0\nVERTEX 2 0 0\nVERTEX 2 1 -0\n\
        ENDLOOP\nENDFACET\nENDSOLID second patch\n";

    #[test]
    fn binary_stl_reads_solid_header_and_shares_box_vertices() {
        let mesh = Mesh::box_mesh(&Plane::world_xy(), 2.0, 3.0, 4.0);
        let mut bytes = mesh.to_binary_stl().unwrap();
        bytes[..5].copy_from_slice(b"solid");
        let read = Mesh::from_stl(&bytes).unwrap();
        assert_eq!(read.vertex_count(), 8);
        assert_eq!(read.triangle_count(), 12);
        assert_eq!(read.bbox(), mesh.bbox());
        assert!((read.volume() - 24.0).abs() < 1e-12);
        assert!((read.area() - 52.0).abs() < 1e-12);
    }

    #[test]
    fn ascii_stl_uses_winding_and_welds_across_solids() {
        let mesh = Mesh::from_stl(ASCII.as_bytes()).unwrap();
        assert_eq!(mesh.vertex_count(), 4);
        assert_eq!(mesh.indices, [[0, 1, 2], [2, 1, 3]]);
        assert_eq!(mesh.normals, [Vec3::Z; 4]);
        assert!((mesh.area() - 2.0).abs() < 1e-12);
    }

    #[test]
    fn rejects_invalid_stl_before_returning_any_geometry() {
        let mesh = Mesh::box_mesh(&Plane::world_xy(), 2.0, 3.0, 4.0);
        let mut bytes = mesh.to_binary_stl().unwrap();
        assert!(Mesh::from_stl(&bytes[..bytes.len() - 1]).is_err());
        bytes[96..100].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(Mesh::from_stl(&bytes).unwrap_err().contains("STL range"));
        let degenerate = ASCII.replace("vertex 0 1 0", "vertex 1 0 0");
        assert!(Mesh::from_stl(degenerate.as_bytes())
            .unwrap_err()
            .contains("zero area"));
        let truncated = ASCII.trim_end_matches("ENDSOLID second patch\n");
        assert!(Mesh::from_stl(truncated.as_bytes())
            .unwrap_err()
            .contains("endsolid"));
    }
}
