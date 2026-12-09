use super::snapping::SNAP_DISTANCE;
use super::{screen_segment_hit, ViewportProjection, CURVE_SEGS};
use mantis_kernel::{Curve, Vec3};

pub(super) struct NearCurve {
    curve: Curve,
    samples: Vec<(f64, Vec3)>,
}

impl NearCurve {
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
                let distance = measure(point);
                let depth = project.depth(point);
                if distance <= SNAP_DISTANCE * SNAP_DISTANCE
                    && best.is_none_or(|(current, current_depth, _)| {
                        distance < current || (distance == current && depth < current_depth)
                    })
                {
                    best = Some((distance, depth, point));
                }
            }
        }
        best.map(|(_, _, point)| point)
    }
}
