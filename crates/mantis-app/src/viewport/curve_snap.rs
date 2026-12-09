use super::snapping::SNAP_DISTANCE;
use super::{screen_segment_hit, ViewportProjection, CURVE_SEGS};
use mantis_kernel::{Curve, Plane, Vec3};
use std::f64::consts::{PI, TAU};

pub(super) struct CurveSnap {
    curve: Curve,
    samples: Vec<(f64, Vec3)>,
}

impl CurveSnap {
    pub fn new(curve: Curve) -> Self {
        let mut parameters: Vec<_> = (0..=CURVE_SEGS)
            .map(|index| index as f64 / CURVE_SEGS as f64)
            .collect();
        if let Curve::Nurbs(spline) = &curve {
            if let Some(knots) = spline
                .knots
                .get(spline.degree..=spline.control_points.len())
            {
                if let (Some(&first), Some(&last)) = (knots.first(), knots.last()) {
                    let length = last - first;
                    if length.is_finite() && length > 0.0 {
                        parameters.extend(
                            knots
                                .iter()
                                .map(|knot| (knot - first) / length)
                                .filter(|value| (0.0..=1.0).contains(value)),
                        );
                    }
                }
            }
        }
        parameters.sort_unstable_by(f64::total_cmp);
        parameters.dedup();
        let samples = parameters
            .into_iter()
            .map(|t| (t, curve.point_at(t)))
            .collect();
        Self { curve, samples }
    }

    pub fn point_near(&self, project: &ViewportProjection, pointer: egui::Pos2) -> Option<Vec3> {
        let mut best = None;
        let measure = |point| {
            project
                .point(point)
                .map_or(f32::INFINITY, |screen| screen.distance_sq(pointer))
        };
        for pair in self.samples.windows(2) {
            let [(start, a), (end, b)] = [pair[0], pair[1]];
            // Rendered chords locate likely intervals. The final point comes
            // from evaluating the original curve, including its curvature.
            if screen_segment_hit(project, pointer, a, b, SNAP_DISTANCE + 4.0).is_none() {
                continue;
            }
            let mut lo = start;
            let mut hi = end;
            for _ in 0..20 {
                let third = (hi - lo) / 3.0;
                let left = lo + third;
                let right = hi - third;
                if measure(self.curve.point_at(left)) <= measure(self.curve.point_at(right)) {
                    hi = right;
                } else {
                    lo = left;
                }
            }
            for point in [a, b, self.curve.point_at((lo + hi) * 0.5)] {
                consider_point(&mut best, project, pointer, point);
            }
        }
        best.map(|(_, _, point)| point)
    }

    pub fn perpendicular_point(
        &self,
        project: &ViewportProjection,
        pointer: egui::Pos2,
        reference: Vec3,
    ) -> Option<Vec3> {
        let circular = match self.curve {
            Curve::Circle { plane, radius } => Some((plane, radius, None)),
            Curve::Arc {
                plane,
                radius,
                start_angle,
                end_angle,
            } => Some((plane, radius, Some([start_angle, end_angle]))),
            _ => None,
        };
        if let Some((plane, radius, interval)) = circular {
            return self
                .circular_perpendicular(project, pointer, reference, plane, radius, interval);
        }
        let error = |parameter| {
            let point = self.curve.point_at(parameter);
            let offset = point - reference;
            let tangent = self.curve.tangent_at(parameter);
            if tangent.length_sq() == 0.0 || offset.length_sq() <= 1e-18 {
                return f64::NAN;
            }
            offset.normalized().dot(tangent)
        };
        let mut best = None;
        for pair in self.samples.windows(2) {
            let [(start, a), (end, b)] = [pair[0], pair[1]];
            if screen_segment_hit(project, pointer, a, b, SNAP_DISTANCE + 4.0).is_none() {
                continue;
            }
            let midpoint = (start + end) * 0.5;
            let samples = [start, midpoint, end].map(|parameter| (parameter, error(parameter)));
            for (parameter, residual) in samples {
                if residual.abs() <= 1e-8 {
                    consider_point(&mut best, project, pointer, self.curve.point_at(parameter));
                }
            }
            for pair in samples.windows(2) {
                let [(left, left_error), (right, right_error)] = [pair[0], pair[1]];
                if let Some(parameter) =
                    refine_perpendicular(left, left_error, right, right_error, error)
                {
                    consider_point(&mut best, project, pointer, self.curve.point_at(parameter));
                }
            }
        }
        best.map(|(_, _, point)| point)
    }

    fn circular_perpendicular(
        &self,
        project: &ViewportProjection,
        pointer: egui::Pos2,
        reference: Vec3,
        plane: Plane,
        radius: f64,
        interval: Option<[f64; 2]>,
    ) -> Option<Vec3> {
        let offset = reference - plane.origin;
        let u = offset.dot(plane.x_axis);
        let v = offset.dot(plane.y_axis);
        if u.hypot(v) <= radius.abs() * 1e-12 {
            return self.point_near(project, pointer);
        }
        let angle = v.atan2(u);
        let mut best = None;
        for angle in [angle, angle + PI] {
            let angle = if let Some([start, end]) = interval {
                let Some(angle) = angle_on_arc(angle, start, end) else {
                    continue;
                };
                angle
            } else {
                angle
            };
            let (sin, cos) = angle.sin_cos();
            let point = plane.origin + (plane.x_axis * cos + plane.y_axis * sin) * radius;
            consider_point(&mut best, project, pointer, point);
        }
        best.map(|(_, _, point)| point)
    }
}

pub(super) fn angle_on_arc(angle: f64, start: f64, end: f64) -> Option<f64> {
    let span = end - start;
    let mut offset = ((angle - start) * span.signum()).rem_euclid(TAU);
    if TAU - offset <= 1e-10 {
        offset = 0.0;
    }
    (offset <= span.abs() + 1e-10).then(|| start + span.signum() * offset.min(span.abs()))
}

fn refine_perpendicular(
    mut left: f64,
    mut left_error: f64,
    mut right: f64,
    right_error: f64,
    error: impl Fn(f64) -> f64,
) -> Option<f64> {
    if !left_error.is_finite()
        || !right_error.is_finite()
        || left_error.is_sign_positive() == right_error.is_sign_positive()
    {
        return None;
    }
    // Refine the sign change in the tangent dot product on the source curve.
    // An apparent sign change at a cusp is not a perpendicular foot.
    for _ in 0..28 {
        let middle = (left + right) * 0.5;
        let residual = error(middle);
        if !residual.is_finite() {
            return None;
        }
        if residual.abs() <= 1e-8 {
            return Some(middle);
        }
        if residual.is_sign_positive() == left_error.is_sign_positive() {
            left = middle;
            left_error = residual;
        } else {
            right = middle;
        }
    }
    let middle = (left + right) * 0.5;
    (error(middle).abs() <= 1e-7).then_some(middle)
}

fn consider_point(
    best: &mut Option<(f32, f64, Vec3)>,
    project: &ViewportProjection,
    pointer: egui::Pos2,
    point: Vec3,
) {
    if let Some(screen) = project.point(point) {
        let distance = screen.distance_sq(pointer);
        let depth = project.depth(point);
        if distance <= SNAP_DISTANCE * SNAP_DISTANCE
            && best.is_none_or(|(current, current_depth, _)| {
                distance < current || (distance == current && depth < current_depth)
            })
        {
            *best = Some((distance, depth, point));
        }
    }
}
