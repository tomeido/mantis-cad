//! Wavefront OBJ polygon mesh import.

use crate::{Mesh, Vec3};

pub const MAX_OBJ_BYTES: usize = 64 * 1024 * 1024;
const MAX_VERTICES: usize = 500_000;
const MAX_TRIANGLES: usize = 1_000_000;
const MAX_FACE_VERTICES: usize = 4096;

impl Mesh {
    /// Read polygon geometry, preserving authored positions and winding.
    pub fn from_obj(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_OBJ_BYTES {
            return Err("OBJ file exceeds 64 MiB.".into());
        }
        let text = std::str::from_utf8(bytes).map_err(|_| "OBJ files must be UTF-8 text.")?;
        let mut mesh = Mesh::new();
        let mut continued = String::new();
        for (line_number, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            let line = line.split('#').next().unwrap_or_default().trim();
            if let Some(fragment) = line.strip_suffix('\\') {
                continued.push_str(fragment);
                continued.push(' ');
                continue;
            }
            let result = if continued.is_empty() {
                read_record(&mut mesh, line)
            } else {
                continued.push_str(line);
                let result = read_record(&mut mesh, &continued);
                continued.clear();
                result
            };
            result.map_err(|error| format!("OBJ line {}: {error}", line_number + 1))?;
        }
        if !continued.is_empty() {
            return Err("OBJ file ends with an incomplete continued line.".into());
        }
        if mesh.indices.is_empty() {
            return Err("OBJ file contains no polygon faces.".into());
        }
        mesh.recompute_normals();
        Ok(mesh)
    }
}

fn read_record(mesh: &mut Mesh, line: &str) -> Result<(), String> {
    let mut tokens = line.split_ascii_whitespace();
    match tokens.next() {
        Some("v") => {
            if mesh.positions.len() >= MAX_VERTICES {
                return Err("OBJ mesh exceeds 500,000 vertices.".into());
            }
            let mut coordinate = || {
                tokens
                    .next()
                    .and_then(|token| token.parse::<f64>().ok())
                    .filter(|number| number.abs() <= 1e12)
                    .ok_or("Vertices require finite XYZ coordinates within ±1e12.")
            };
            mesh.positions
                .push(Vec3::new(coordinate()?, coordinate()?, coordinate()?));
        }
        Some("f") => {
            let mut face = tokens
                .take(MAX_FACE_VERTICES + 1)
                .map(|token| position_index(token, mesh.positions.len()))
                .collect::<Result<Vec<_>, _>>()?;
            if face.len() > MAX_FACE_VERTICES {
                return Err("A single OBJ face exceeds 4,096 vertices.".into());
            }
            if face.len() > 3 && face.first() == face.last() {
                face.pop();
            }
            if face.len() < 3 {
                return Err("A face needs at least three vertices.".into());
            }

            let triangles = triangulate(&mesh.positions, &face)?;
            if mesh.indices.len() + triangles.len() > MAX_TRIANGLES {
                return Err("OBJ mesh exceeds 1,000,000 triangles.".into());
            }
            mesh.indices.extend(triangles);
        }
        _ => {} // Only polygon positions and faces affect the imported mesh.
    }
    Ok(())
}

fn position_index(token: &str, positions: usize) -> Result<u32, String> {
    let mut references = token.split('/');
    let index = references
        .next()
        .unwrap_or_default()
        .parse::<i64>()
        .map_err(|_| "Invalid face vertex reference.")?;
    let texture = references.next();
    let normal = references.next();
    let valid_reference = |value: &str| value.parse::<i64>().is_ok_and(|n| n != 0);
    if references.next().is_some()
        || texture
            .is_some_and(|value| !valid_reference(value) && !(value.is_empty() && normal.is_some()))
        || normal.is_some_and(|value| !valid_reference(value))
    {
        return Err("Invalid face vertex reference.".into());
    }
    let resolved = match index {
        1.. => usize::try_from(index - 1).ok(),
        ..=-1 => usize::try_from(index.unsigned_abs())
            .ok()
            .and_then(|offset| positions.checked_sub(offset)),
        0 => None,
    };
    resolved
        .filter(|&value| value < positions)
        .map(|value| value as u32)
        .ok_or_else(|| format!("Face vertex {index} is outside the available vertices."))
}

fn triangulate(positions: &[Vec3], face: &[u32]) -> Result<Vec<[u32; 3]>, String> {
    let point = |index: usize| positions[face[index] as usize];
    let origin = point(0);
    let normal = (1..face.len() - 1).fold(Vec3::ZERO, |sum, i| {
        sum + (point(i) - origin).cross(point(i + 1) - origin)
    });
    if normal == Vec3::ZERO {
        return Err("Face has zero area.".into());
    }
    if face.len() == 3 {
        return Ok(vec![[face[0], face[1], face[2]]]);
    }

    let [x, y, z] = [normal.x.abs(), normal.y.abs(), normal.z.abs()];
    let mut projected = Vec::with_capacity(face.len() * 2);
    for i in 0..face.len() {
        let delta = point(i) - origin;
        let uv = if x >= y && x >= z {
            [delta.y, delta.z]
        } else if y >= z {
            [delta.z, delta.x]
        } else {
            [delta.x, delta.y]
        };
        projected.extend(uv);
    }
    let triangles =
        earcutr::earcut(&projected, &[], 2).map_err(|_| "Could not triangulate polygon face.")?;
    let deviation = earcutr::deviation(&projected, &[], 2, &triangles);
    if triangles.is_empty() || !deviation.is_finite() || deviation > 1e-8 {
        return Err("Could not triangulate polygon face without changing its area.".into());
    }
    let mut mesh_triangles = Vec::with_capacity(triangles.len() / 3);
    for triangle in triangles.chunks_exact(3) {
        let [a, b, c] = [triangle[0], triangle[1], triangle[2]];
        let orientation = (point(b) - point(a)).cross(point(c) - point(a)).dot(normal);
        if orientation == 0.0 {
            return Err("Polygon triangulation produced a zero-area triangle.".into());
        }
        mesh_triangles.push(if orientation > 0.0 {
            [face[a], face[b], face[c]]
        } else {
            [face[a], face[c], face[b]]
        });
    }
    Ok(mesh_triangles)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Plane;

    #[test]
    fn obj_mesh_round_trips_the_existing_export() {
        let box_mesh = Mesh::box_mesh(&Plane::world_xy(), 2.0, 3.0, 4.0);
        let read = Mesh::from_obj(box_mesh.to_obj().as_bytes()).unwrap();
        assert_eq!(read.positions, box_mesh.positions);
        assert_eq!(read.indices, box_mesh.indices);
        assert!((read.volume() - 24.0).abs() < 1e-12);
    }

    #[test]
    fn obj_mesh_handles_concave_faces_negative_indices_and_continuations() {
        let text = "\u{feff}# Concave clockwise polygon\n\
            v 0 0 0\nv 3 0 0\nv 3 3 0\nv 2 3 0\nv 2 1 0\nv 1 1 0\nv 1 3 0\nv 0 3 0\n\
            vt 0 0\nvn 0 0 1\nmtllib example.mtl\n\
            f -1//1 -2/1 -3/1/1 -4 \\\n            -5 -6 -7 -8 # clockwise from above\n";
        let mesh = Mesh::from_obj(text.as_bytes()).unwrap();
        assert_eq!(mesh.triangle_count(), 6);
        assert!((mesh.area() - 7.0).abs() < 1e-12);
        assert!(mesh.normals.iter().all(|normal| *normal == -Vec3::Z));
    }

    #[test]
    fn obj_mesh_rejects_out_of_range_and_invalid_faces() {
        let vertices = "v 0 0 0\nv 1 0 0\nv 0 1 0\n";
        for face in [
            "f 0 2 3",
            "f 1 2 4",
            "f -4 -2 -1",
            "f 1// 2 3",
            "f 1 2 2",
            "f 1 2",
        ] {
            let text = format!("{vertices}{face}\n");
            let error = Mesh::from_obj(text.as_bytes()).unwrap_err();
            assert!(error.starts_with("OBJ line 4:"), "{error}");
        }
        assert!(Mesh::from_obj(b"v NaN 0 0\nf 1 2 3").is_err());
        assert!(Mesh::from_obj(b"v 0 0 0\n")
            .unwrap_err()
            .contains("no polygon faces"));
    }
}
