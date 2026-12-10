//! Binary and ASCII STL interchange.

use crate::{Mesh, Vec3};
use std::collections::HashMap;
use std::fmt::Write as _;

pub const MAX_STL_BYTES: usize = 64 * 1024 * 1024;
const MAX_VERTICES: usize = 500_000;
const MAX_FACETS: usize = 1_000_000;
const BINARY_HEADER_BYTES: usize = 84;
const BINARY_FACET_BYTES: usize = 50;

impl Mesh {
    /// Write oriented triangles in the binary STL single-precision format.
    pub fn to_binary_stl(&self) -> Result<Vec<u8>, String> {
        let count = self.stl_facet_count()?;
        let size = self
            .indices
            .len()
            .checked_mul(BINARY_FACET_BYTES)
            .and_then(|bytes| bytes.checked_add(BINARY_HEADER_BYTES))
            .ok_or("STL file is too large.")?;
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(size)
            .map_err(|_| "Insufficient memory to export STL.")?;
        bytes.extend_from_slice(b"MantisCAD binary STL");
        bytes.resize(BINARY_HEADER_BYTES - 4, 0);
        bytes.extend_from_slice(&count.to_le_bytes());

        for (i, triangle) in self.indices.iter().enumerate() {
            let vertices = self
                .stl_points(*triangle, i + 1)?
                .map(|point| [point.x as f32, point.y as f32, point.z as f32]);
            if !vertices
                .iter()
                .flatten()
                .all(|coordinate| coordinate.is_finite())
            {
                return Err(format!(
                    "Triangle {} has coordinates outside STL range.",
                    i + 1
                ));
            }
            // Use the serialized coordinates after single-precision quantization.
            let rounded = vertices.map(|[x, y, z]| Vec3::new(x.into(), y.into(), z.into()));
            let normal = stl_normal(rounded, i + 1)?;
            for value in [normal.x as f32, normal.y as f32, normal.z as f32]
                .into_iter()
                .chain(vertices.into_iter().flatten())
            {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
            bytes.extend_from_slice(&0_u16.to_le_bytes());
        }
        Ok(bytes)
    }

    /// Write readable STL text with the model coordinates in decimal form.
    pub fn to_ascii_stl(&self) -> Result<String, String> {
        self.stl_facet_count()?;
        let mut text = String::from("solid MantisCAD\n");
        for (i, triangle) in self.indices.iter().enumerate() {
            let vertices = self.stl_points(*triangle, i + 1)?;
            if !vertices.iter().copied().all(stl_coordinate_range) {
                return Err(format!(
                    "Triangle {} has coordinates outside STL range.",
                    i + 1
                ));
            }
            let normal = stl_normal(vertices, i + 1)?;
            // A facet contains twelve shortest-round-trip scientific numbers.
            text.try_reserve(450)
                .map_err(|_| "Insufficient memory to export STL.")?;
            writeln!(
                text,
                "  facet normal {:e} {:e} {:e}\n    outer loop",
                normal.x, normal.y, normal.z
            )
            .unwrap();
            for point in vertices {
                writeln!(
                    text,
                    "      vertex {:e} {:e} {:e}",
                    point.x, point.y, point.z
                )
                .unwrap();
            }
            text.push_str("    endloop\n  endfacet\n");
        }
        text.push_str("endsolid MantisCAD\n");
        Ok(text)
    }

    fn stl_facet_count(&self) -> Result<u32, String> {
        if self.indices.is_empty() {
            return Err("STL export needs at least one triangle.".into());
        }
        u32::try_from(self.indices.len()).map_err(|_| "Too many triangles for STL.".into())
    }

    fn stl_points(&self, indices: [u32; 3], facet: usize) -> Result<[Vec3; 3], String> {
        let mut vertices = [Vec3::ZERO; 3];
        for (index, vertex) in indices.into_iter().zip(&mut vertices) {
            *vertex = *self
                .positions
                .get(index as usize)
                .ok_or_else(|| format!("Triangle {facet} references a missing vertex."))?;
        }
        Ok(vertices)
    }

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

fn stl_normal([a, b, c]: [Vec3; 3], facet: usize) -> Result<Vec3, String> {
    let normal = (b - a).cross(c - a);
    let length = normal.x.hypot(normal.y).hypot(normal.z);
    if length == 0.0 {
        return Err(format!("Triangle {facet} has zero area at STL precision."));
    }
    Ok(normal / length)
}

fn stl_coordinate_range(point: Vec3) -> bool {
    [point.x, point.y, point.z]
        .into_iter()
        .all(|value| value.abs() <= f32::MAX as f64)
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
            if !stl_coordinate_range(point) {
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
    fn ascii_stl_export_preserves_precision_and_facet_direction() {
        let mesh = Mesh {
            positions: vec![Vec3::X, Vec3::new(1.0 + 1e-9, 0.0, 0.0), Vec3::Y],
            indices: vec![[0, 1, 2]],
            normals: vec![-Vec3::Z; 3],
        };
        assert!(mesh.to_binary_stl().is_err());
        let ascii = mesh.to_ascii_stl().unwrap();
        let mut lines = ascii.lines();
        assert_eq!(lines.next(), Some("solid MantisCAD"));
        let normal: Vec<f64> = lines
            .next()
            .unwrap()
            .split_ascii_whitespace()
            .skip(2)
            .map(|number| number.parse().unwrap())
            .collect();
        assert_eq!(normal, [0.0, 0.0, 1.0]);
        assert!(ascii.ends_with("endsolid MantisCAD\n"));
        let imported = Mesh::from_stl(ascii.as_bytes()).unwrap();
        assert_eq!(imported.positions, mesh.positions);
        assert_eq!(imported.indices, mesh.indices);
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
