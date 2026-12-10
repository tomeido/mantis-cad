//! Closest-point projection onto mesh faces, edges, and vertices.

use crate::{math::EPS, mesh_deform::validate_mesh};
use crate::{rotation_frame::Frame, Curve, Mat4, Mesh, Plane, Vec3};

const MAX_TRIANGLES: usize = 8192;
const MAX_SAMPLES: usize = 2048;
const MAX_WORK: usize = 40_000_000;

struct Triangle {
    points: [Vec3; 3],
    normal: Vec3,
    component: usize,
}

impl Triangle {
    fn new(points: [Vec3; 3], component: usize, tolerance: f64) -> Option<Self> {
        let [a, b, c] = points;
        let normal = (b - a).cross(c - a);
        let magnitude = normal.length();
        if !magnitude.is_finite() || magnitude <= tolerance * tolerance {
            return None;
        }
        Some(Self {
            points,
            normal: normal / magnitude,
            component,
        })
    }

    fn smooth_normal(&self, point: Vec3, normals: [Vec3; 3]) -> Vec3 {
        let [a, b, c] = self.points;
        let weights = [(b, c), (c, a), (a, b)]
            .map(|(start, end)| (start - point).cross(end - point).dot(self.normal).max(0.0));
        let scale = weights.into_iter().fold(0.0_f64, f64::max);
        if !scale.is_finite() || scale <= 0.0 {
            return self.normal;
        }
        let interpolated = normals
            .into_iter()
            .zip(weights)
            .fold(Vec3::ZERO, |sum, (normal, area)| {
                sum + normal.normalized() * (area / scale)
            })
            .normalized();
        if interpolated.is_finite() && interpolated.dot(self.normal) > EPS {
            interpolated
        } else {
            self.normal
        }
    }

    fn closest(&self, point: Vec3, tolerance: f64) -> Vec3 {
        let [a, b, c] = self.points;
        let projected = point - self.normal * (point - a).dot(self.normal);
        let edges = [(a, b), (b, c), (c, a)];
        if edges.iter().all(|&(start, end)| {
            (end - start).cross(projected - start).dot(self.normal) >= -tolerance * tolerance
        }) {
            return projected;
        }
        edges
            .into_iter()
            .map(|(start, end)| {
                let edge = end - start;
                let t = ((point - start).dot(edge) / edge.length_sq()).clamp(0.0, 1.0);
                start + edge * t
            })
            .min_by(|a, b| a.distance(point).total_cmp(&b.distance(point)))
            .unwrap()
    }
}

fn component_root(parents: &mut [usize], mut i: usize) -> usize {
    while parents[i] != i {
        parents[i] = parents[parents[i]];
        i = parents[i];
    }
    i
}

/// Closest point queries on a validated mesh. The work allowance is shared
/// across all inputs handled by the same operation.
pub struct MeshPull {
    triangles: Vec<Triangle>,
    tolerance: f64,
    available: usize,
}

impl MeshPull {
    pub fn new(mesh: &Mesh, tolerance: f64) -> Result<Self, String> {
        if !tolerance.is_finite() || tolerance <= 0.0 {
            return Err("Pull tolerance must be finite and positive.".into());
        }
        if mesh.indices.is_empty()
            || mesh.indices.len() > MAX_TRIANGLES
            || mesh.positions.len() > MAX_TRIANGLES * 3
        {
            return Err(format!(
                "Pull requires a mesh with 1 to {MAX_TRIANGLES} triangles."
            ));
        }
        if mesh.positions.iter().any(|p| !p.is_finite()) {
            return Err("Pull target mesh contains a non-finite vertex.".into());
        }
        let mut parents: Vec<_> = (0..mesh.positions.len()).collect();
        let mut triangles = Vec::with_capacity(mesh.indices.len());
        for indices in &mesh.indices {
            let [ia, ib, ic] = indices.map(|index| index as usize);
            let [a, b, c] = [ia, ib, ic].map(|i| mesh.positions.get(i).copied());
            let [Some(a), Some(b), Some(c)] = [a, b, c] else {
                return Err("Pull target mesh contains an invalid triangle index.".into());
            };
            let Some(triangle) = Triangle::new([a, b, c], ia, tolerance) else {
                continue;
            };
            let root = component_root(&mut parents, ia);
            let b_root = component_root(&mut parents, ib);
            let c_root = component_root(&mut parents, ic);
            parents[b_root] = root;
            parents[c_root] = root;
            triangles.push(triangle);
        }
        if triangles.is_empty() {
            return Err("Pull target has no nondegenerate triangles.".into());
        }
        for triangle in &mut triangles {
            triangle.component = component_root(&mut parents, triangle.component);
        }
        Ok(Self {
            triangles,
            tolerance,
            available: MAX_WORK,
        })
    }

    fn nearest(&mut self, point: Vec3) -> Result<(Vec3, &Triangle), String> {
        if !point.is_finite() {
            return Err("Cannot pull a point outside the numeric range.".into());
        }
        self.available = self
            .available
            .checked_sub(self.triangles.len())
            .ok_or("Pull exceeds the work limit. Reduce samples or mesh resolution.")?;
        self.triangles
            .iter()
            .map(|triangle| {
                let hit = triangle.closest(point, self.tolerance);
                (hit, triangle, hit.distance(point))
            })
            .filter(|(hit, _, distance)| hit.is_finite() && distance.is_finite())
            .min_by(|a, b| a.2.total_cmp(&b.2))
            .map(|(hit, triangle, _)| (hit, triangle))
            .ok_or_else(|| "Cannot pull this geometry within the numeric range.".into())
    }

    pub fn point(&mut self, point: Vec3) -> Result<Vec3, String> {
        self.nearest(point).map(|(hit, _)| hit)
    }

    /// Orient a base plane to the closest face at the supplied world point.
    /// Uniform scaling acts about the base point before placement.
    pub fn orient_plane(
        &mut self,
        source: &Plane,
        target: Vec3,
        scale: f64,
        flip: bool,
        rotation: f64,
    ) -> Result<Mat4, String> {
        let (point, triangle) = self.nearest(target)?;
        orient_frame(source, point, triangle.normal, scale, flip, rotation)
    }

    /// Sample a curve and pull every sample to the closest mesh location.
    /// Runs on disconnected mesh components yield separate polylines.
    pub fn curve(&mut self, source: &Curve, samples: usize) -> Result<Vec<Curve>, String> {
        if !(3..=MAX_SAMPLES).contains(&samples) {
            return Err(format!("Pull samples must be from 3 to {MAX_SAMPLES}."));
        }
        let closed = source.is_closed();
        let mut parameters = source.corner_parameters();
        parameters.extend((0..=samples).map(|i| i as f64 / samples as f64));
        parameters.sort_by(f64::total_cmp);
        parameters.dedup_by(|a, b| (*a - *b).abs() <= 1e-12);
        if parameters.len() > MAX_SAMPLES + 1 {
            return Err("Pull exceeds the curve sample limit.".into());
        }
        let mut runs: Vec<(usize, Vec<Vec3>)> = Vec::new();
        for t in parameters {
            let (point, triangle) = self.nearest(source.point_at(t))?;
            let component = triangle.component;
            if runs.last().is_none_or(|(id, _)| *id != component) {
                runs.push((component, vec![point]));
            } else {
                let points = &mut runs.last_mut().unwrap().1;
                if points.last().unwrap().distance(point) > self.tolerance {
                    points.push(point);
                }
            }
        }
        let closes_on_target = closed && runs.len() == 1;
        if closed && runs.len() > 1 && runs[0].0 == runs.last().unwrap().0 {
            let (_, mut tail) = runs.pop().unwrap();
            if tail.last().unwrap().distance(runs[0].1[0]) <= self.tolerance {
                tail.pop();
            }
            tail.append(&mut runs[0].1);
            runs[0].1 = tail;
        }
        Ok(runs
            .into_iter()
            .filter_map(|(_, mut points)| {
                if closes_on_target
                    && points.len() > 1
                    && points[0].distance(*points.last().unwrap()) <= self.tolerance.max(EPS)
                {
                    points.pop();
                }
                let min = if closes_on_target { 3 } else { 2 };
                (points.len() >= min).then_some(Curve::Polyline {
                    points,
                    closed: closes_on_target,
                })
            })
            .collect())
    }
}

/// Place a working plane on the nearest triangle of a mesh. The query
/// streams over faces and uses the full supported mesh size.
pub fn orient_on_mesh(
    mesh: &Mesh,
    source: &Plane,
    target: Vec3,
    scale: f64,
    flip: bool,
    rotation: f64,
    smooth: bool,
) -> Result<Mat4, String> {
    const TOLERANCE: f64 = 1e-8;
    validate_mesh(
        mesh,
        "OrientOnSrf",
        "OrientOnSrf exceeds the mesh size limit.",
    )?;
    if !target.is_finite() {
        return Err("OrientOnSrf needs a finite target point.".into());
    }
    let (hit, triangle, indices, _) = mesh
        .indices
        .iter()
        .filter_map(|&indices| {
            let indices = indices.map(|index| index as usize);
            let vertices = indices.map(|index| mesh.positions[index]);
            let triangle = Triangle::new(vertices, 0, TOLERANCE)?;
            let point = triangle.closest(target, TOLERANCE);
            let distance = point.distance(target);
            (point.is_finite() && distance.is_finite())
                .then_some((point, triangle, indices, distance))
        })
        .min_by(|first, second| first.3.total_cmp(&second.3))
        .ok_or("OrientOnSrf needs a mesh with nondegenerate triangles.")?;
    let normal = if smooth && mesh.normals.len() == mesh.positions.len() {
        triangle.smooth_normal(hit, indices.map(|index| mesh.normals[index]))
    } else {
        triangle.normal
    };
    orient_frame(source, hit, normal, scale, flip, rotation)
}

fn orient_frame(
    source: &Plane,
    point: Vec3,
    normal: Vec3,
    scale: f64,
    flip: bool,
    rotation: f64,
) -> Result<Mat4, String> {
    if !scale.is_finite() || scale <= 0.0 || !rotation.is_finite() {
        return Err("OrientOnSrf needs a positive finite scale and finite rotation.".into());
    }
    let source_normal = source.normal();
    let source_x = source.x_axis.normalized();
    if !source.origin.is_finite()
        || !source_normal.is_finite()
        || !source_x.is_finite()
        || source_normal == Vec3::ZERO
        || source_x == Vec3::ZERO
    {
        return Err("OrientOnSrf needs a valid source plane.".into());
    }
    let normal = normal * if flip { -1.0 } else { 1.0 };
    let heading = if normal.cross(source_x).length() > EPS {
        source_x
    } else {
        source.y_axis
    };
    let start = Frame::new(source_normal, source_x);
    let face = Frame::new(normal, heading);
    let roll = Mat4::rotation_axis(Vec3::ZERO, normal, rotation);
    let end = Frame::new(normal, roll.transform_vector(face.normal));
    let placement = start.transform_to(&end, source.origin, point);
    let mapping = if scale == 1.0 {
        placement
    } else {
        placement * Mat4::scaling_uniform(source.origin, scale)
    };
    if mapping.0.iter().flatten().any(|value| !value.is_finite()) {
        return Err("OrientOnSrf exceeds the supported coordinate range.".into());
    }
    Ok(mapping)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_orientation_interpolates_vertex_normals_on_dense_meshes() {
        let normals = [
            Vec3::Z,
            (Vec3::X + Vec3::Z).normalized(),
            (Vec3::Y + Vec3::Z).normalized(),
        ];
        let mesh = Mesh {
            positions: vec![Vec3::ZERO, Vec3::X * 2.0, Vec3::Y * 2.0],
            normals: normals.to_vec(),
            indices: vec![[0, 1, 2]; 9_000],
        };
        let target = Vec3::new(0.5, 0.5, 3.0);
        let plane = Plane::world_xy();
        let smooth = orient_on_mesh(&mesh, &plane, target, 1.0, false, 0.0, true).unwrap();
        let face = orient_on_mesh(&mesh, &plane, target, 1.0, false, 0.0, false).unwrap();
        let normal = (normals[0] * 0.5 + normals[1] * 0.25 + normals[2] * 0.25).normalized();
        assert!(smooth.transform_vector(Vec3::Z).distance(normal) < 1e-9);
        assert!(face.transform_vector(Vec3::Z).distance(Vec3::Z) < 1e-9);
        assert!(
            smooth
                .transform_point(Vec3::ZERO)
                .distance(Vec3::new(0.5, 0.5, 0.0))
                < 1e-9
        );
    }

    #[test]
    fn orient_a_base_plane_to_the_closest_mesh_face() {
        let mesh = Mesh {
            positions: vec![Vec3::ZERO, Vec3::Y * 4.0, Vec3::Z * 4.0],
            indices: vec![[0, 1, 2]],
            normals: Vec::new(),
        };
        let mut target = MeshPull::new(&mesh, 1e-7).unwrap();
        let source = Plane::world_xy_at(Vec3::new(2.0, 3.0, 4.0));
        let near = Vec3::new(1.0, 1.0, 1.0);
        let result = target.orient_plane(&source, near, 2.0, false, 0.0).unwrap();
        assert!(
            result
                .transform_point(source.origin)
                .distance(Vec3::new(0.0, 1.0, 1.0))
                < 1e-9
        );
        assert!(result.transform_vector(Vec3::Z).distance(Vec3::X * 2.0) < 1e-9);
        assert!(result.transform_vector(Vec3::X).distance(Vec3::Y * 2.0) < 1e-9);
        let flipped = target
            .orient_plane(&source, near, 1.0, true, std::f64::consts::FRAC_PI_2)
            .unwrap();
        assert!(flipped.transform_vector(Vec3::Z).distance(-Vec3::X) < 1e-9);
        assert!(flipped.transform_vector(Vec3::X).distance(-Vec3::Z) < 1e-9);
    }
}
