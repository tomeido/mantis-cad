use crate::{
    mesh_deform::{deform_mesh_with_faces, validate_mesh},
    BBox, Mat4, Mesh, Vec3,
};

const SIZE_ERROR: &str = "CageEdit exceeds the mesh size limit.";

pub const CAGE_CORNERS: [&str; 8] = ["000", "100", "010", "110", "001", "101", "011", "111"];

/// Rest cage corners are ordered by the x, y, and z high-side bits.
pub fn cage_corners(bounds: BBox) -> [Vec3; 8] {
    std::array::from_fn(|index| {
        Vec3::new(
            if index & 1 == 0 {
                bounds.min.x
            } else {
                bounds.max.x
            },
            if index & 2 == 0 {
                bounds.min.y
            } else {
                bounds.max.y
            },
            if index & 4 == 0 {
                bounds.min.z
            } else {
                bounds.max.z
            },
        )
    })
}

pub fn cage_bounds(bounds: BBox) -> Result<BBox, String> {
    if bounds.is_empty() || !bounds.min.is_finite() || !bounds.max.is_finite() {
        return Err("CageEdit needs finite mesh bounds.".into());
    }
    let size = bounds.diagonal();
    if !size.is_finite() {
        return Err("CageEdit exceeds the supported coordinate range.".into());
    }
    let padding = (size * 0.025).max(1e-6);
    let extend = |min: f64, max: f64| {
        let tolerance = 32.0 * f64::EPSILON * min.abs().max(max.abs()).max(1.0);
        if max - min <= tolerance {
            let pad = padding.max(tolerance);
            (min - pad, max + pad)
        } else {
            (min, max)
        }
    };
    let (left, right) = extend(bounds.min.x, bounds.max.x);
    let (front, back) = extend(bounds.min.y, bounds.max.y);
    let (bottom, top) = extend(bounds.min.z, bounds.max.z);
    Ok(BBox {
        min: Vec3::new(left, front, bottom),
        max: Vec3::new(right, back, top),
    })
}

struct Cage {
    min: Vec3,
    size: Vec3,
    displacement: [Vec3; 8],
    tolerance: f64,
}

impl Cage {
    fn new(bounds: BBox, controls: [Vec3; 8]) -> Result<Self, String> {
        let size = bounds.max - bounds.min;
        if size.x <= 0.0
            || size.y <= 0.0
            || size.z <= 0.0
            || !size.length().is_finite()
            || controls.iter().any(|point| !point.is_finite())
        {
            return Err("CageEdit needs a finite box and eight finite control points.".into());
        }
        let corners = cage_corners(bounds);
        let displacement: [Vec3; 8] = std::array::from_fn(|i| controls[i] - corners[i]);
        if displacement.iter().any(|delta| !delta.length().is_finite()) {
            return Err("CageEdit exceeds the supported coordinate range.".into());
        }
        let extent = displacement
            .iter()
            .map(|delta| delta.length())
            .fold(size.length(), f64::max);
        Ok(Self {
            min: bounds.min,
            size,
            displacement,
            tolerance: extent * 1e-3,
        })
    }

    fn x(&self, point: Vec3) -> f64 {
        (point.x - self.min.x) / self.size.x
    }

    fn point(&self, point: Vec3, x: f64) -> Vec3 {
        let y = (point.y - self.min.y) / self.size.y;
        let z = (point.z - self.min.z) / self.size.z;
        let [a, b, c, d, e, f, g, h] = self.displacement;
        let bottom = a.lerp(b, x).lerp(c.lerp(d, x), y);
        let top = e.lerp(f, x).lerp(g.lerp(h, x), y);
        point + bottom.lerp(top, z)
    }

    fn needs_split(&self, a: Vec3, b: Vec3, from_x: f64, to_x: f64) -> bool {
        let first = self.point(a, from_x);
        let last = self.point(b, to_x);
        [0.25, 0.5, 0.75].into_iter().any(|fraction| {
            let middle = a.lerp(b, fraction);
            let station = from_x * (1.0 - fraction) + to_x * fraction;
            self.point(middle, station)
                .distance(first.lerp(last, fraction))
                > self.tolerance
        })
    }

    fn split_face(&self, vertices: [Vec3; 3], stations: [f64; 3]) -> bool {
        let [a, b, c] = vertices;
        let [first, second, third] = stations;
        let center = a / 3.0 + b / 3.0 + c / 3.0;
        let x = first / 3.0 + second / 3.0 + third / 3.0;
        let faceted =
            self.point(a, first) / 3.0 + self.point(b, second) / 3.0 + self.point(c, third) / 3.0;
        self.point(center, x).distance(faceted) > self.tolerance
    }
}

/// Apply a trilinear 2x2x2 control cage to a mesh, refining shared edges
/// before moving vertices to preserve closure where the surface bends.
pub fn deform_with_cage(mesh: &Mesh, bounds: BBox, controls: [Vec3; 8]) -> Result<Mesh, String> {
    let cage = Cage::new(bounds, controls)?;
    let shift = cage.displacement[0];
    if cage.displacement.iter().all(|offset| *offset == shift) {
        validate_mesh(mesh, "CageEdit", SIZE_ERROR)?;
        if shift == Vec3::ZERO {
            return Ok(mesh.clone());
        }
        let result = mesh.transformed(&Mat4::translation(shift));
        validate_mesh(&result, "CageEdit", SIZE_ERROR)?;
        return Ok(result);
    }
    deform_mesh_with_faces(
        mesh,
        "CageEdit",
        SIZE_ERROR,
        |point| {
            let station = cage.x(point);
            if station.is_finite() {
                Ok(station)
            } else {
                Err("CageEdit exceeds the supported coordinate range.".into())
            }
        },
        |a, b, x, y| cage.needs_split(a, b, x, y),
        Some(|points, stations| cage.split_face(points, stations)),
        |point, x| Ok(cage.point(point, x)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{solid::check_mesh_topology, Plane};

    #[test]
    fn a_moved_box_corner_deforms_the_top_surface_and_preserves_mesh_closure() {
        let mesh = Mesh::box_mesh(&Plane::world_xy(), 2.0, 2.0, 2.0);
        let bounds = cage_bounds(mesh.bbox()).unwrap();
        let mut controls = cage_corners(bounds);
        assert_eq!(deform_with_cage(&mesh, bounds, controls).unwrap(), mesh);
        controls[7] = controls[7] + Vec3::Z;
        let result = deform_with_cage(&mesh, bounds, controls).unwrap();
        assert!(result.indices.len() > mesh.indices.len());
        for point in [
            Vec3::ZERO,
            Vec3::new(2.0, 2.0, 3.0),
            Vec3::new(1.0, 1.0, 2.25),
        ] {
            assert!(result
                .positions
                .iter()
                .any(|candidate| candidate.distance(point) < 1e-9));
        }
        let check = check_mesh_topology(&result, 1e-8).unwrap();
        assert_eq!(check.boundary_edges, 0);
        assert!(!check.has_integrity_issues(), "{check:?}");
        assert!((result.volume() - 9.0).abs() < 0.01);
    }

    #[test]
    fn cage_refines_a_face_whose_edges_have_no_deformation() {
        let mesh = Mesh {
            positions: vec![Vec3::X, Vec3::Y, Vec3::Z],
            indices: vec![[0, 1, 2]],
            normals: Vec::new(),
        };
        let bounds = mesh.bbox();
        let mut controls = cage_corners(bounds);
        controls[7] = controls[7] + Vec3::new(1.0, 1.0, 1.0);
        let result = deform_with_cage(&mesh, bounds, controls).unwrap();
        assert!(result.indices.len() > 1);
        assert!(result
            .positions
            .iter()
            .any(|point| point.x + point.y + point.z > 1.02));
    }

    #[test]
    fn zero_width_axes_receive_finite_editable_cage_controls() {
        let bounds = cage_bounds(BBox::from_points([&Vec3::ZERO, &(Vec3::X + Vec3::Y)])).unwrap();
        assert!(bounds.min.z < 0.0 && bounds.max.z > 0.0);
        assert_eq!(bounds.min.x, 0.0);
        assert_eq!(bounds.max.y, 1.0);
    }
}
