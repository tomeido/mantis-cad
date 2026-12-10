use crate::{
    curve_deform::deform_curve_polyline,
    mesh_deform::{validate_mesh, MAX_FACES, MAX_VERTICES},
    polycurve::{PolyCurve, MAX_POLYCURVE_SEGMENTS},
    Curve, Mat4, Mesh, Plane, Vec3,
};
use std::{collections::BTreeMap, f64::consts::TAU};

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

    fn matrix_at(&self, station: f64) -> Mat4 {
        if station <= 0.0 || station >= self.length {
            return Mat4::translation(self.displacement(station));
        }
        let plane = Plane::from_normal(self.origin, self.direction);
        Mat4::scaling_in_plane(&plane, Vec3::new(1.0, 1.0, self.factor))
    }

    fn curve(&self, curve: &Curve) -> Result<Curve, String> {
        match curve {
            Curve::Line { a, b } => {
                let mut points = Vec::new();
                self.add_stretched_edge(*a, *b, &mut points)?;
                let end = *b + self.displacement(self.station(*b)?);
                let span = *b - *a;
                if points.len() == 1 || self.direction.cross(span).length() <= 1e-10 * span.length()
                {
                    return Ok(Curve::Line {
                        a: points[0],
                        b: end,
                    });
                }
                points.push(end);
                Ok(Curve::Polyline {
                    points,
                    closed: false,
                })
            }
            Curve::Polyline { points, closed } => {
                let mut result = Vec::new();
                let count = points.len().saturating_sub(usize::from(!closed));
                for (&a, &b) in points.iter().zip(points.iter().cycle().skip(1)).take(count) {
                    self.add_stretched_edge(a, b, &mut result)?;
                    if result.len() > 65_536 {
                        return Err("Stretch exceeds the curve sampling limit.".into());
                    }
                }
                if let Some(last) = points.last().filter(|_| !closed) {
                    result.push(*last + self.displacement(self.station(*last)?));
                }
                if *closed && result.last() == result.first() {
                    result.pop();
                }
                Ok(Curve::Polyline {
                    points: result,
                    closed: *closed,
                })
            }
            Curve::Circle { plane, radius } => self.circular(curve, plane, *radius, 0.0, TAU),
            Curve::Arc {
                plane,
                radius,
                start_angle,
                end_angle,
            } => self.circular(curve, plane, *radius, *start_angle, *end_angle),
            Curve::Nurbs(spline) => {
                let mut min = f64::INFINITY;
                let mut max = -f64::INFINITY;
                for &point in &spline.control_points {
                    let position = self.station(point)?;
                    min = min.min(position);
                    max = max.max(position);
                }
                if self.single_interval(min, max) {
                    return Ok(curve.transformed(&self.matrix_at(min * 0.5 + max * 0.5)));
                }
                self.sample(curve)
            }
            Curve::PolyCurve(poly) => {
                let mut pieces = Vec::new();
                for segment in poly.segments() {
                    match self.curve(segment)? {
                        Curve::PolyCurve(deformed) => pieces.extend_from_slice(deformed.segments()),
                        piece => pieces.push(piece),
                    }
                    if pieces.len() > MAX_POLYCURVE_SEGMENTS {
                        return self.sample(curve);
                    }
                }
                match PolyCurve::new(pieces, poly.is_closed()) {
                    Ok(segmented) => Ok(Curve::PolyCurve(segmented)),
                    Err(_) => self.sample(curve),
                }
            }
        }
    }

    fn single_interval(&self, min: f64, max: f64) -> bool {
        max <= 0.0 || min >= self.length || (min >= 0.0 && max <= self.length)
    }

    fn circular(
        &self,
        curve: &Curve,
        plane: &Plane,
        radius: f64,
        start: f64,
        end: f64,
    ) -> Result<Curve, String> {
        let sweep = end - start;
        if !sweep.is_finite() || sweep == 0.0 || sweep.abs() > TAU * (1.0 + 1e-10) {
            return self.sample(curve);
        }
        let center = self.station(plane.origin)?;
        let x = plane.x_axis.dot(self.direction) * radius;
        let y = plane.y_axis.dot(self.direction) * radius;
        let amplitude = x.hypot(y);
        if amplitude <= 64.0 * f64::EPSILON * radius.abs().max(1.0) {
            return Ok(curve.transformed(&self.matrix_at(center)));
        }
        let phase = y.atan2(x);
        let lesser_angle = start.min(end);
        let mut boundaries = vec![0.0, 1.0];
        for boundary in [0.0, self.length] {
            let cosine = (boundary - center) / amplitude;
            if cosine.abs() < 1.0 {
                let offset = cosine.acos();
                for angle in [phase - offset, phase + offset] {
                    let angle = lesser_angle + (angle - lesser_angle).rem_euclid(TAU);
                    let t = (angle - start) / sweep;
                    if t > 1e-13 && t < 1.0 - 1e-13 {
                        boundaries.push(t);
                    }
                }
            }
        }
        boundaries.sort_by(f64::total_cmp);
        boundaries.dedup_by(|left, right| (*left - *right).abs() <= 1e-13);
        if boundaries.len() == 2 {
            let midway = self.station(curve.point_at(0.5))?;
            let region = if midway == 0.0 || midway == self.length {
                self.station(curve.point_at(0.25))?
            } else {
                midway
            };
            return Ok(curve.transformed(&self.matrix_at(region)));
        }
        let pieces = boundaries
            .windows(2)
            .map(|span| {
                let midway = self.station(curve.point_at((span[0] + span[1]) * 0.5))?;
                Ok(curve
                    .subcurve(span[0], span[1])?
                    .transformed(&self.matrix_at(midway)))
            })
            .collect::<Result<Vec<_>, String>>()?;
        match PolyCurve::new(pieces, curve.is_closed()) {
            Ok(poly) => Ok(Curve::PolyCurve(poly)),
            Err(_) => self.sample(curve),
        }
    }

    fn add_stretched_edge(&self, a: Vec3, b: Vec3, output: &mut Vec<Vec3>) -> Result<(), String> {
        let from = self.station(a)?;
        let to = self.station(b)?;
        output.push(a + self.displacement(from));
        let mut stations = [0.0, self.length];
        if from > to {
            stations.reverse();
        }
        for station in stations {
            if station > from.min(to) && station < from.max(to) {
                let t = (station - from) / (to - from);
                output.push(a.lerp(b, t) + self.displacement(station));
            }
        }
        Ok(())
    }

    fn sample(&self, curve: &Curve) -> Result<Curve, String> {
        deform_curve_polyline(
            curve,
            "Stretch",
            self.length / 32.0,
            |point| self.station(point),
            |point, station| Ok(point + self.displacement(station)),
        )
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

/// Stretch editable curves. Lines, polylines and circular pieces are split
/// analytically at the bounds of the interval. Multi-region splines are sampled.
pub fn stretch_curve(
    curve: &Curve,
    start: Vec3,
    end: Vec3,
    amount: f64,
    absolute_length: bool,
    rigid: bool,
) -> Result<Curve, String> {
    let axis = StretchAxis::new(start, end, amount, absolute_length)?;
    if axis.factor == 1.0 {
        return Ok(curve.clone());
    }
    let result = if rigid {
        let bbox = curve.bbox();
        if bbox.is_empty() {
            return Err("Stretch needs a curve with finite points.".into());
        }
        let moved = axis.displacement(axis.station(bbox.center())?);
        curve.transformed(&Mat4::translation(moved))
    } else {
        axis.curve(curve)?
    };
    let bounds = result.bbox();
    if bounds.is_empty() || !bounds.min.is_finite() || !bounds.max.is_finite() {
        return Err("Stretch exceeds the supported coordinate range.".into());
    }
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
    use crate::solid::check_mesh_topology;

    #[test]
    fn stretch_preserves_straight_segments_and_inserts_exact_corners() {
        let line = Curve::Line {
            a: Vec3::ZERO,
            b: Vec3::new(4.0, 0.0, 4.0),
        };
        let curve = stretch_curve(&line, Vec3::Z, Vec3::Z * 3.0, 2.0, false, false).unwrap();
        let Curve::Polyline {
            points,
            closed: false,
        } = curve
        else {
            panic!("expected a line strip with two exact corners");
        };
        assert_eq!(
            points,
            vec![
                Vec3::ZERO,
                Vec3::new(1.0, 0.0, 1.0),
                Vec3::new(3.0, 0.0, 5.0),
                Vec3::new(4.0, 0.0, 6.0)
            ]
        );
        let parallel = Curve::Line {
            a: Vec3::ZERO,
            b: Vec3::Z * 4.0,
        };
        let result = stretch_curve(&parallel, Vec3::Z, Vec3::Z * 3.0, 2.0, false, false).unwrap();
        assert_eq!(
            result,
            Curve::Line {
                a: Vec3::ZERO,
                b: Vec3::Z * 6.0
            }
        );
    }

    #[test]
    fn stretch_splits_a_circle_into_exact_analytic_pieces() {
        let center = Vec3::X;
        let guide = Curve::Circle {
            plane: Plane::world_xy_at(center),
            radius: 2.0,
        };
        let result = stretch_curve(&guide, Vec3::ZERO, Vec3::X * 2.0, 2.0, false, false).unwrap();
        let Curve::PolyCurve(poly) = result else {
            panic!("expected a circle with exact split spans")
        };
        assert!(poly.is_closed());
        assert_eq!(poly.segments().len(), 5);
        assert_eq!(
            poly.segments()
                .iter()
                .filter(|c| matches!(c, Curve::Nurbs(_)))
                .count(),
            2
        );
        let extrema = poly
            .segments()
            .iter()
            .map(Curve::bbox)
            .reduce(|a, b| a.union(b))
            .unwrap();
        assert!((extrema.min.x + 1.0).abs() < 1e-8 && (extrema.max.x - 5.0).abs() < 1e-8);
    }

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
