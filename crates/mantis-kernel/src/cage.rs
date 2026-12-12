use crate::{
    mesh_deform::{deform_mesh_with_faces, validate_mesh},
    BBox, Curve, Mat4, Mesh, NurbsCurve, Vec3,
};

const MAX_CURVE_POINTS: usize = 65_536;
const SIZE_ERROR: &str = "CageEdit exceeds the mesh size limit.";

pub const CAGE_CORNERS: [&str; 8] = ["000", "100", "010", "110", "001", "101", "011", "111"];
pub const CAGE_EDGES: [(usize, usize); 12] = [
    (0, 1),
    (2, 3),
    (4, 5),
    (6, 7),
    (0, 2),
    (1, 3),
    (4, 6),
    (5, 7),
    (0, 4),
    (1, 5),
    (2, 6),
    (3, 7),
];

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

/// A live eight-point box cage and its optional local influence region.
pub struct Cage {
    bounds: BBox,
    size: Vec3,
    displacement: [Vec3; 8],
    tolerance: f64,
    falloff: Option<f64>,
}

impl Cage {
    pub fn new(bounds: BBox, controls: [Vec3; 8]) -> Result<Self, String> {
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
            bounds,
            size,
            displacement,
            tolerance: extent * 1e-3,
            falloff: None,
        })
    }

    /// A positive distance fades the influence outside the rest box. Zero
    /// selects the global deformation used by existing cages.
    pub fn with_falloff(mut self, distance: f64) -> Result<Self, String> {
        if !distance.is_finite() || distance < 0.0 {
            return Err("CageEdit falloff must be finite and nonnegative.".into());
        }
        self.falloff = (distance > 0.0).then_some(distance);
        Ok(self)
    }

    fn x(&self, point: Vec3) -> f64 {
        (point.x - self.bounds.min.x) / self.size.x
    }

    fn offset(&self, x: f64, y: f64, z: f64) -> Vec3 {
        let [a, b, c, d, e, f, g, h] = self.displacement;
        let bottom = a.lerp(b, x).lerp(c.lerp(d, x), y);
        let top = e.lerp(f, x).lerp(g.lerp(h, x), y);
        bottom.lerp(top, z)
    }

    fn outside(&self, point: Vec3) -> Vec3 {
        let BBox { min, max } = self.bounds;
        point
            - Vec3::new(
                point.x.clamp(min.x, max.x),
                point.y.clamp(min.y, max.y),
                point.z.clamp(min.z, max.z),
            )
    }

    fn influence(&self, point: Vec3) -> f64 {
        self.falloff.map_or(1.0, |distance| {
            let t = (self.outside(point) / distance).length().min(1.0);
            (1.0 - t) * (1.0 - t) * (1.0 + 2.0 * t)
        })
    }

    fn bounded(&self, object: BBox) -> bool {
        self.outside(object.min) == Vec3::ZERO && self.outside(object.max) == Vec3::ZERO
    }

    fn touches_region(&self, object: BBox, falloff: f64) -> bool {
        let span = |lo: f64, hi: f64, rest_lo: f64, rest_hi: f64| {
            (rest_lo - hi).max(lo - rest_hi).max(0.0) / falloff
        };
        let separation = Vec3::new(
            span(
                object.min.x,
                object.max.x,
                self.bounds.min.x,
                self.bounds.max.x,
            ),
            span(
                object.min.y,
                object.max.y,
                self.bounds.min.y,
                self.bounds.max.y,
            ),
            span(
                object.min.z,
                object.max.z,
                self.bounds.min.z,
                self.bounds.max.z,
            ),
        );
        separation.length_sq() < 1.0
    }

    fn point(&self, point: Vec3, x: f64) -> Vec3 {
        let weight = self.influence(point);
        if weight == 0.0 {
            return point;
        }
        let y = (point.y - self.bounds.min.y) / self.size.y;
        let z = (point.z - self.bounds.min.z) / self.size.z;
        point + self.offset(x, y, z) * weight
    }

    fn affine(&self) -> Option<Mat4> {
        let [a, b, c, d, e, f, g, h] = self.displacement;
        let x = b - a;
        let y = c - a;
        let z = e - a;
        let tolerance = self.tolerance * 1e-7;
        for (actual, expected) in [
            (d, a + x + y),
            (f, a + x + z),
            (g, a + y + z),
            (h, a + x + y + z),
        ] {
            if actual.distance(expected) > tolerance {
                return None;
            }
        }
        let mut transform = Mat4::identity();
        for (i, (axis, offset)) in [Vec3::X, Vec3::Y, Vec3::Z]
            .into_iter()
            .zip([x / self.size.x, y / self.size.y, z / self.size.z])
            .enumerate()
        {
            let column = axis + offset;
            transform.0[i] = [column.x, column.y, column.z, 0.0];
        }
        let min = self.bounds.min;
        let translation =
            a - x * (min.x / self.size.x) - y * (min.y / self.size.y) - z * (min.z / self.size.z);
        transform.0[3] = [translation.x, translation.y, translation.z, 1.0];
        Some(transform)
    }

    fn mapped(&self, point: Vec3) -> Result<Vec3, String> {
        let mapped = self.point(point, self.x(point));
        if mapped.is_finite() {
            return Ok(mapped);
        }
        Err("CageEdit exceeds the supported coordinate range.".into())
    }

    fn line(&self, a: Vec3, b: Vec3) -> Result<Curve, String> {
        let start = self.mapped(a)?;
        let end = self.mapped(b)?;
        let first_sample = self.mapped(a.lerp(b, 1.0 / 3.0))? - start;
        let last_sample = self.mapped(a.lerp(b, 2.0 / 3.0))? - start;
        let span = end - start;
        // A trilinear map restricted to a line is cubic. Recover its
        // Bézier controls from the mapped endpoints and two interior values.
        let first = start + first_sample * 3.0 - last_sample * 1.5 + span / 3.0;
        let last = start + last_sample * 3.0 - first_sample * 1.5 - span * (5.0 / 6.0);
        let tolerance = 1e-9 * span.length().max(1.0);
        if !first.is_finite() || !last.is_finite() {
            return Err("CageEdit exceeds the supported coordinate range.".into());
        }
        if first.distance(start.lerp(end, 1.0 / 3.0)) <= tolerance
            && last.distance(start.lerp(end, 2.0 / 3.0)) <= tolerance
        {
            return Ok(Curve::Line { a: start, b: end });
        }
        Ok(Curve::Nurbs(NurbsCurve {
            degree: 3,
            control_points: vec![start, first, last, end],
            weights: vec![1.0; 4],
            knots: vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        }))
    }

    fn sample_curve(&self, curve: &Curve) -> Result<Curve, String> {
        let mut parameters = curve.corner_parameters();
        let falloff = self.falloff.filter(|_| !self.bounded(curve.bbox()));
        if let (Some(falloff), Curve::Line { a, b }) = (falloff, curve) {
            parameters.extend([0.0, 1.0]);
            if let Some([start, end]) = self.line_box_interval(*a, *b, falloff) {
                parameters.extend((0..=128).map(|i| start + (end - start) * f64::from(i) / 128.0));
            }
            if let Some(interval) = self.line_box_interval(*a, *b, 0.0) {
                parameters.extend(interval);
            }
        } else {
            let samples = falloff.map_or(128.0, |distance| {
                (curve.length() / distance * 4.0).ceil().max(128.0)
            });
            if samples >= MAX_CURVE_POINTS as f64 {
                return Err("CageEdit exceeds the curve sampling limit.".into());
            }
            let count = samples as usize;
            parameters.extend((0..=count).map(|i| i as f64 / count as f64));
        }
        parameters.sort_by(f64::total_cmp);
        if falloff.is_some() {
            parameters.dedup();
        } else {
            parameters.dedup_by(|a, b| (*a - *b).abs() < 1e-12);
        }
        if parameters.len() >= MAX_CURVE_POINTS {
            return Err("CageEdit exceeds the curve sampling limit.".into());
        }
        let mut points = Vec::new();
        let mut first = self.mapped(curve.point_at(0.0))?;
        for pair in parameters.windows(2) {
            let next = self.mapped(curve.point_at(pair[1]))?;
            self.sample_interval(curve, [pair[0], pair[1]], [first, next], &mut points, 0)?;
            first = next;
        }
        let closed = curve.is_closed();
        if !closed {
            points.push(first);
        }
        if points.len() < 2 {
            return Err("CageEdit needs a nonempty curve.".into());
        }
        Ok(Curve::Polyline { points, closed })
    }

    fn line_box_interval(&self, a: Vec3, b: Vec3, padding: f64) -> Option<[f64; 2]> {
        let mut start: f64 = 0.0;
        let mut end: f64 = 1.0;
        let direction = b - a;
        let min = self.bounds.min;
        let max = self.bounds.max;
        for (origin, delta, low, high) in [
            (a.x, direction.x, min.x, max.x),
            (a.y, direction.y, min.y, max.y),
            (a.z, direction.z, min.z, max.z),
        ] {
            let low = low - padding;
            let high = high + padding;
            if delta == 0.0 {
                if origin < low || origin > high {
                    return None;
                }
                continue;
            }
            let first = (low - origin) / delta;
            let last = (high - origin) / delta;
            start = start.max(first.min(last));
            end = end.min(first.max(last));
            if start > end {
                return None;
            }
        }
        Some([start, end])
    }

    fn sample_interval(
        &self,
        curve: &Curve,
        parameter: [f64; 2],
        points: [Vec3; 2],
        output: &mut Vec<Vec3>,
        depth: usize,
    ) -> Result<(), String> {
        if output.len() >= MAX_CURVE_POINTS - 1 {
            return Err("CageEdit exceeds the curve sampling limit.".into());
        }
        let [a, b] = points;
        let [start, end] = parameter;
        let span = end - start;
        let quarter = self.mapped(curve.point_at(start + span * 0.25))?;
        let middle = self.mapped(curve.point_at(start + span * 0.5))?;
        let last = self.mapped(curve.point_at(start + span * 0.75))?;
        let deviation = quarter
            .distance(a.lerp(b, 0.25))
            .max(middle.distance(a.lerp(b, 0.5)))
            .max(last.distance(a.lerp(b, 0.75)));
        if deviation > self.tolerance {
            if depth == 24 {
                return Err("CageEdit cannot resolve the curve at this model precision.".into());
            }
            let pivot = start + span * 0.5;
            self.sample_interval(curve, [start, pivot], [a, middle], output, depth + 1)?;
            self.sample_interval(curve, [pivot, end], [middle, b], output, depth + 1)?;
        } else {
            output.push(a);
        }
        Ok(())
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
        if let Some(falloff) = self.falloff {
            let facet = BBox::from_points(&vertices);
            if !self.touches_region(facet, falloff) {
                return false;
            }
            if facet.diagonal() > falloff * 0.5
                && vertices.iter().all(|point| self.influence(*point) == 0.0)
            {
                return true;
            }
        }
        let [first, second, third] = stations;
        let center = a / 3.0 + b / 3.0 + c / 3.0;
        let x = first / 3.0 + second / 3.0 + third / 3.0;
        let faceted =
            self.point(a, first) / 3.0 + self.point(b, second) / 3.0 + self.point(c, third) / 3.0;
        self.point(center, x).distance(faceted) > self.tolerance
    }

    /// Preserve exact affine curves and cubic images of source lines within
    /// the cage. Nonlinear images across the local region become polylines.
    pub fn deform_curve(&self, curve: &Curve) -> Result<Curve, String> {
        let local_bounds = self.falloff.map(|distance| (curve.bbox(), distance));
        let result = if local_bounds.is_some_and(|(bounds, d)| !self.touches_region(bounds, d)) {
            curve.clone()
        } else if local_bounds.is_some_and(|(bounds, _)| !self.bounded(bounds)) {
            if self.displacement.iter().all(|offset| *offset == Vec3::ZERO) {
                curve.clone()
            } else {
                self.sample_curve(curve)?
            }
        } else if let Some(transform) = self.affine() {
            curve.transformed(&transform)
        } else if let Curve::Line { a, b } = curve {
            self.line(*a, *b)?
        } else {
            self.sample_curve(curve)?
        };
        let bounds = result.bbox();
        if bounds.is_empty() || !bounds.min.is_finite() || !bounds.max.is_finite() {
            return Err("CageEdit exceeds the supported coordinate range.".into());
        }
        Ok(result)
    }

    /// Refine shared mesh edges before moving vertices to preserve closure.
    pub fn deform_mesh(&self, mesh: &Mesh) -> Result<Mesh, String> {
        let local_bounds = self.falloff.map(|distance| (mesh.bbox(), distance));
        if local_bounds.is_some_and(|(bounds, d)| !self.touches_region(bounds, d)) {
            validate_mesh(mesh, "CageEdit", SIZE_ERROR)?;
            return Ok(mesh.clone());
        }
        let shift = self.displacement[0];
        if (shift == Vec3::ZERO || local_bounds.is_none_or(|(bounds, _)| self.bounded(bounds)))
            && self.displacement.iter().all(|offset| *offset == shift)
        {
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
                let station = self.x(point);
                if station.is_finite() {
                    Ok(station)
                } else {
                    Err("CageEdit exceeds the supported coordinate range.".into())
                }
            },
            |a, b, x, y| self.needs_split(a, b, x, y),
            Some(|points, stations| self.split_face(points, stations)),
            |point, x| Ok(self.point(point, x)),
        )
    }

    /// Move the object's center and align it with the local cage directions.
    pub fn rigid_transform(&self, object: BBox) -> Result<Mat4, String> {
        if object.is_empty() || !object.min.is_finite() || !object.max.is_finite() {
            return Err("Rigid CageEdit needs finite object bounds.".into());
        }
        let center = object.min.lerp(object.max, 0.5);
        let weight = self.influence(center);
        if weight == 0.0 {
            return Ok(Mat4::identity());
        }
        let u = self.x(center);
        let v = (center.y - self.bounds.min.y) / self.size.y;
        let w = (center.z - self.bounds.min.z) / self.size.z;
        let [a, b, c, d, e, f, g, h] = self.displacement;
        let dx = (b - a).lerp(d - c, v).lerp((f - e).lerp(h - g, v), w);
        let dy = (c - a).lerp(d - b, u).lerp((g - e).lerp(h - f, u), w);
        let mut dx = dx / self.size.x * weight;
        let mut dy = dy / self.size.y * weight;
        if let Some(falloff) = self.falloff.filter(|_| weight < 1.0) {
            let outside = self.outside(center) / falloff;
            let t = outside.length();
            let gradient = (outside / t) * (-6.0 * t * (1.0 - t) / falloff);
            let offset = self.offset(u, v, w);
            dx = dx + offset * gradient.x;
            dy = dy + offset * gradient.y;
        }
        let x = (Vec3::X + dx).normalized();
        let y_guide = (Vec3::Y + dy).normalized();
        let z = x.cross(y_guide).normalized();
        if !z.is_finite() || z == Vec3::ZERO {
            return Err("Rigid CageEdit needs independent local cage directions.".into());
        }
        let mut transform = Mat4::identity();
        for (column, axis) in transform.0.iter_mut().zip([x, z.cross(x), z]) {
            *column = [axis.x, axis.y, axis.z, 0.0];
        }
        let shift = self.mapped(center)? - transform.transform_vector(center);
        if !shift.is_finite() {
            return Err("CageEdit exceeds the supported coordinate range.".into());
        }
        transform.0[3] = [shift.x, shift.y, shift.z, 1.0];
        Ok(transform)
    }
}

pub fn deform_curve_with_cage(
    curve: &Curve,
    bounds: BBox,
    controls: [Vec3; 8],
) -> Result<Curve, String> {
    Cage::new(bounds, controls)?.deform_curve(curve)
}

pub fn deform_with_cage(mesh: &Mesh, bounds: BBox, controls: [Vec3; 8]) -> Result<Mesh, String> {
    Cage::new(bounds, controls)?.deform_mesh(mesh)
}

pub fn rigid_cage_transform(
    object: BBox,
    bounds: BBox,
    controls: [Vec3; 8],
) -> Result<Mat4, String> {
    Cage::new(bounds, controls)?.rigid_transform(object)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{solid::check_mesh_topology, Plane};

    #[test]
    fn local_cage_preserves_curve_geometry_outside_and_resolves_a_small_influence_region() {
        let bounds = BBox {
            min: Vec3::ZERO,
            max: Vec3::new(2.0, 2.0, 2.0),
        };
        let controls = cage_corners(bounds).map(|point| point + Vec3::Z * 2.0);
        let cage = Cage::new(bounds, controls)
            .unwrap()
            .with_falloff(1.0)
            .unwrap();
        let source = Curve::Line {
            a: Vec3::new(-1000.0, 1.0, 0.5),
            b: Vec3::new(1000.0, 1.0, 0.5),
        };
        let Curve::Polyline {
            points,
            closed: false,
        } = cage.deform_curve(&source).unwrap()
        else {
            panic!("Expected an open line with a local nonlinear deformation");
        };
        assert_eq!(points.first(), Some(&source.point_at(0.0)));
        assert_eq!(points.last(), Some(&source.point_at(1.0)));
        for (x, z) in [
            (-1.0, 0.5),
            (-0.5, 1.5),
            (0.0, 2.5),
            (2.0, 2.5),
            (2.5, 1.5),
            (3.0, 0.5),
        ] {
            assert!(points
                .iter()
                .any(|point| point.distance(Vec3::new(x, 1.0, z)) < 1e-9));
        }
        let outside = Curve::Line {
            a: Vec3::new(5.0, 0.0, 0.0),
            b: Vec3::new(6.0, 0.0, 0.0),
        };
        assert_eq!(cage.deform_curve(&outside).unwrap(), outside);
        assert_eq!(
            cage.rigid_transform(outside.bbox()).unwrap(),
            Mat4::identity()
        );
    }

    #[test]
    fn local_cage_refines_shared_mesh_edges_across_the_falloff() {
        let bounds = BBox {
            min: Vec3::ZERO,
            max: Vec3::new(2.0, 2.0, 2.0),
        };
        let controls = cage_corners(bounds).map(|point| point + Vec3::Z * 2.0);
        let cage = Cage::new(bounds, controls)
            .unwrap()
            .with_falloff(1.0)
            .unwrap();
        let plane = Plane::world_xy_at(Vec3::new(-2.0, 0.25, 0.5));
        let mesh = Mesh::box_mesh(&plane, 4.0, 1.0, 1.0);
        let deformed = cage.deform_mesh(&mesh).unwrap();
        assert!(deformed.indices.len() > mesh.indices.len());
        let check = check_mesh_topology(&deformed, 1e-8).unwrap();
        assert_eq!(check.boundary_edges, 0);
        assert!(!check.has_integrity_issues(), "{check:?}");
        for (x, z) in [(-2.0, 0.5), (-0.5, 1.5), (0.0, 2.5), (2.0, 2.5)] {
            assert!(deformed
                .positions
                .iter()
                .any(|point| point.distance(Vec3::new(x, 0.25, z)) < 1e-9));
        }
    }

    #[test]
    fn rigid_cage_motion_follows_local_rotation_and_keeps_distances() {
        let bounds = BBox {
            min: Vec3::ZERO,
            max: Vec3::new(2.0, 2.0, 2.0),
        };
        let corners = cage_corners(bounds);
        let rotation = Mat4::rotation_axis(Vec3::ZERO, Vec3::Z, std::f64::consts::FRAC_PI_2);
        let rotated = corners.map(|point| rotation.transform_point(point));
        let transform = rigid_cage_transform(bounds, bounds, rotated).unwrap();
        for (point, expected) in corners.into_iter().zip(rotated) {
            assert!(transform.transform_point(point).distance(expected) < 1e-9);
        }

        let mut controls = corners;
        controls[7] = controls[7] + Vec3::Z;
        let transform = rigid_cage_transform(bounds, bounds, controls).unwrap();
        let center = transform.transform_point(bounds.center());
        assert!(center.distance(Vec3::new(1.0, 1.0, 1.125)) < 1e-9);
        let distance = transform
            .transform_point(bounds.min)
            .distance(transform.transform_point(bounds.max));
        assert!((distance - bounds.diagonal()).abs() < 1e-9);
        assert!((transform.linear_determinant() - 1.0).abs() < 1e-9);
    }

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
    fn curve_cage_returns_the_exact_cubic_image_of_a_diagonal_line() {
        let bounds = BBox {
            min: Vec3::ZERO,
            max: Vec3::new(2.0, 2.0, 2.0),
        };
        let line = Curve::Line {
            a: bounds.min,
            b: bounds.max,
        };
        let mut controls = cage_corners(bounds);
        controls[7] = controls[7] + Vec3::Z;
        let result = deform_curve_with_cage(&line, bounds, controls).unwrap();
        let Curve::Nurbs(spline) = &result else {
            panic!("expected an exact cubic")
        };
        assert_eq!(spline.degree, 3);
        for station in [0.0, 0.2, 0.5, 0.8, 1.0] {
            let expected = Vec3::new(
                2.0 * station,
                2.0 * station,
                2.0 * station + station.powi(3),
            );
            assert!(result.point_at(station).distance(expected) < 1e-8);
        }
        let profile = Curve::Circle {
            plane: Plane::world_xy_at(Vec3::Z),
            radius: 0.5,
        };
        let shifted = cage_corners(bounds).map(|point| point + Vec3::Y);
        let translated = deform_curve_with_cage(&profile, bounds, shifted).unwrap();
        let Curve::Circle { plane, radius } = translated else {
            panic!("expected a rigid circle")
        };
        assert_eq!(plane.origin, Vec3::Y + Vec3::Z);
        assert_eq!(radius, 0.5);
        let bent = deform_curve_with_cage(&profile, bounds, controls).unwrap();
        assert!(matches!(bent, Curve::Polyline { closed: true, points } if points.len()>=128));
    }

    #[test]
    fn zero_width_axes_receive_finite_editable_cage_controls() {
        let bounds = cage_bounds(BBox::from_points([&Vec3::ZERO, &(Vec3::X + Vec3::Y)])).unwrap();
        assert!(bounds.min.z < 0.0 && bounds.max.z > 0.0);
        assert_eq!(bounds.min.x, 0.0);
        assert_eq!(bounds.max.y, 1.0);
    }
}
