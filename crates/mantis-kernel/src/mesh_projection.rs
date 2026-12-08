//! Directional projection onto triangle meshes.

use crate::math::EPS;
use crate::polycurve::{join_curves, MAX_JOIN_CURVES};
use crate::{Curve, Mesh, Vec3};

const MAX_TRIANGLES: usize = 8192;
const MAX_SEGMENTS: usize = 2048;
const MAX_WORK: usize = 40_000_000;
const WEIGHT_ROUNDOFF: f64 = 1e-12;

struct Triangle {
    points: [Vec3; 3],
    determinant: f64,
}

fn cross2(a: Vec3, b: Vec3) -> f64 {
    a.x * b.y - a.y * b.x
}

impl Triangle {
    fn weights(&self, point: Vec3) -> [f64; 3] {
        let [a, b, c] = self.points;
        let q = point - a;
        let v = cross2(q, c - a) / self.determinant;
        let w = cross2(b - a, q) / self.determinant;
        [1.0 - v - w, v, w]
    }

    fn height(&self, weights: [f64; 3]) -> f64 {
        self.points.iter().zip(weights).map(|(p, w)| p.z * w).sum()
    }

    fn clipped_projection(&self, a: Vec3, b: Vec3, tolerance: f64) -> Option<(f64, [Vec3; 2])> {
        let w0 = self.weights(a);
        let w1 = self.weights(b);
        let mut interval = [0.0_f64, 1.0_f64];
        let stable = |weight: f64| {
            if weight.abs() <= WEIGHT_ROUNDOFF {
                0.0
            } else {
                weight
            }
        };
        for (s, e) in w0.into_iter().zip(w1) {
            clip(&mut interval, stable(s), stable(e))?;
        }
        let za = self.height(w0);
        let zb = self.height(w1);
        clip(&mut interval, za - a.z + tolerance, zb - b.z + tolerance)?;
        let points = interval.map(|t| {
            let p = a.lerp(b, t);
            Vec3::new(p.x, p.y, za + (zb - za) * t)
        });
        Some((interval[0], points))
    }
}

fn clip(interval: &mut [f64; 2], start: f64, end: f64) -> Option<()> {
    if !start.is_finite() || !end.is_finite() {
        return None;
    }
    if start < 0.0 && end < 0.0 {
        return None;
    }
    if start < 0.0 {
        interval[0] = interval[0].max(start / (start - end));
    } else if end < 0.0 {
        interval[1] = interval[1].min(start / (start - end));
    }
    (interval[0] <= interval[1]).then_some(())
}

/// Prepared triangles and an orthonormal coordinate frame for a single
/// projection direction. The positive local Z axis points toward the target.
pub struct MeshProjection {
    origin: Vec3,
    axes: [Vec3; 3],
    tolerance: f64,
    triangles: Vec<Triangle>,
    remaining_work: usize,
}

impl MeshProjection {
    pub fn new(mesh: &Mesh, direction: Vec3, tolerance: f64) -> Result<Self, String> {
        if !tolerance.is_finite() || tolerance <= 0.0 {
            return Err("Projection tolerance must be finite and positive.".into());
        }
        let z = direction.normalized();
        if !z.is_finite() || z == Vec3::ZERO {
            return Err("Provide a finite nonzero projection direction.".into());
        }
        if mesh.indices.is_empty()
            || mesh.indices.len() > MAX_TRIANGLES
            || mesh.positions.len() > 3 * MAX_TRIANGLES
        {
            return Err(format!(
                "Projection requires a mesh with 1 to {MAX_TRIANGLES} triangles."
            ));
        }
        let x = z.any_perpendicular();
        let mut projection = Self {
            origin: *mesh
                .positions
                .first()
                .ok_or("Projection target mesh has no vertices.")?,
            axes: [x, z.cross(x), z],
            tolerance,
            triangles: Vec::with_capacity(mesh.indices.len()),
            remaining_work: MAX_WORK,
        };
        let points: Vec<_> = mesh
            .positions
            .iter()
            .map(|&point| projection.local(point))
            .collect();
        if points.iter().any(|p| !p.is_finite()) {
            return Err("Projection target mesh contains invalid positions.".into());
        }
        for indices in &mesh.indices {
            let [a, b, c] = indices.map(|id| points.get(id as usize).copied());
            let [Some(a), Some(b), Some(c)] = [a, b, c] else {
                return Err("Projection target mesh contains an invalid triangle index.".into());
            };
            let determinant = cross2(b - a, c - a);
            if determinant.is_finite() && determinant.abs() > tolerance * tolerance {
                projection.triangles.push(Triangle {
                    points: [a, b, c],
                    determinant,
                });
            }
        }
        if projection.triangles.is_empty() {
            return Err("The target has no faces crossing the projection direction.".into());
        }
        Ok(projection)
    }

    fn local(&self, point: Vec3) -> Vec3 {
        let d = point - self.origin;
        let [x, y, z] = self.axes;
        Vec3::new(d.dot(x), d.dot(y), d.dot(z))
    }

    fn world(&self, point: Vec3) -> Vec3 {
        let [x, y, z] = self.axes;
        self.origin + x * point.x + y * point.y + z * point.z
    }

    /// Return the forward intersections in increasing distance order.
    pub fn point(&mut self, point: Vec3) -> Result<Vec<Vec3>, String> {
        self.remaining_work = self
            .remaining_work
            .checked_sub(self.triangles.len())
            .ok_or("Projection exceeds the work limit. Reduce the targets or source geometry.")?;
        let local = self.local(point);
        if !local.is_finite() {
            return Err("Cannot project a point outside the numeric range.".into());
        }
        let mut heights = Vec::new();
        for triangle in &self.triangles {
            let weights = triangle.weights(local);
            if weights.iter().all(|&w| w >= -WEIGHT_ROUNDOFF) {
                let height = triangle.height(weights);
                if height.is_finite() && height >= local.z - self.tolerance {
                    heights.push(height);
                }
            }
        }
        heights.sort_by(f64::total_cmp);
        heights.dedup_by(|a, b| (*a - *b).abs() <= self.tolerance);
        Ok(heights
            .into_iter()
            .map(|z| self.world(Vec3::new(local.x, local.y, z)))
            .collect())
    }

    /// Clip projected curve segments to individual triangle footprints.
    /// Lines and polylines use their exact edges. Smooth curves are sampled.
    pub fn curve(&mut self, curve: &Curve, segments: usize) -> Result<Vec<Curve>, String> {
        if !(3..=MAX_SEGMENTS).contains(&segments) {
            return Err(format!(
                "Projection samples must be from 3 to {MAX_SEGMENTS}."
            ));
        }
        let mut points = match curve {
            Curve::Line { a, b } => vec![*a, *b],
            Curve::Polyline { points, .. } => points.clone(),
            Curve::PolyCurve(poly) => poly.tessellate(segments),
            other => other.tessellate(segments),
        };
        if curve.is_closed()
            && points.len() > 1
            && points[0].distance(*points.last().unwrap()) > EPS
        {
            points.push(points[0]);
        }
        if points.len() > MAX_SEGMENTS + 1 || points.iter().any(|p| !p.is_finite()) {
            return Err("Projection curve exceeds the segment or numeric limit.".into());
        }
        let points: Vec<_> = points.into_iter().map(|point| self.local(point)).collect();
        let mut work = points.len().saturating_mul(self.triangles.len());
        if work > self.remaining_work {
            return Err(
                "Projection exceeds the work limit. Reduce mesh resolution or curve samples."
                    .into(),
            );
        }
        let mut fragments = Vec::<Curve>::new();
        for pair in points.windows(2) {
            let mut hits: Vec<_> = self
                .triangles
                .iter()
                .filter_map(|triangle| {
                    triangle.clipped_projection(pair[0], pair[1], self.tolerance)
                })
                .collect();
            hits.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (_, [a, b]) in hits {
                let a = self.world(a);
                let b = self.world(b);
                if !a.is_finite() || !b.is_finite() {
                    return Err("Projection produced a point outside the numeric range.".into());
                }
                if a.distance(b) <= self.tolerance {
                    continue;
                }
                work = work.saturating_add(fragments.len());
                if work > self.remaining_work {
                    return Err("Projection exceeds the work limit. Reduce mesh resolution or curve samples.".into());
                }
                if fragments.iter().any(|known| {
                    known.point_at(0.).distance(a) <= self.tolerance
                        && known.point_at(1.).distance(b) <= self.tolerance
                }) {
                    continue;
                }
                if fragments.len() == MAX_JOIN_CURVES {
                    return Err("Projection exceeds the curve fragment limit.".into());
                }
                fragments.push(Curve::Line { a, b });
            }
        }
        self.remaining_work -= work;
        if fragments.is_empty() {
            return Ok(Vec::new());
        }
        join_curves(&fragments, self.tolerance)
    }
}
