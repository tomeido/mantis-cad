use super::Curve;
use crate::Vec3;

const MAX_VERTICES: usize = 32_768;
const MAX_COMPARISONS: usize = 8_000_000;

fn push(points: &mut Vec<Vec3>, point: Vec3) -> Result<(), String> {
    if !point.is_finite() || point.x.abs().max(point.y.abs()).max(point.z.abs()) > 1.0e9 {
        return Err("ReducePolyline needs finite coordinates within ±1e9.".into());
    }
    if points.last() != Some(&point) {
        if points.len() >= MAX_VERTICES {
            return Err(format!(
                "ReducePolyline supports up to {MAX_VERTICES} vertices."
            ));
        }
        points.push(point);
    }
    Ok(())
}

fn append_vertices(curve: &Curve, vertices: &mut Vec<Vec3>) -> Result<(), String> {
    match curve {
        Curve::Line { a, b } => {
            push(vertices, *a)?;
            push(vertices, *b)
        }
        Curve::Polyline { points, .. } => {
            points.iter().try_for_each(|&point| push(vertices, point))
        }
        Curve::PolyCurve(polycurve) => polycurve
            .segments()
            .iter()
            .try_for_each(|part| append_vertices(part, vertices)),
        Curve::Nurbs(spline) if spline.degree == 1 && spline.has_valid_data() => {
            let knots = &spline.knots[1..=spline.control_points.len()];
            if knots.windows(2).any(|pair| pair[0] >= pair[1]) {
                return Err("ReducePolyline needs connected degree-one spans.".into());
            }
            let start = knots[0];
            let length = knots[knots.len() - 1] - start;
            if !length.is_finite() || length <= 0.0 {
                return Err("ReducePolyline needs a finite spline domain.".into());
            }
            knots
                .iter()
                .try_for_each(|&knot| push(vertices, curve.point_at((knot - start) / length)))
        }
        _ => Err("ReducePolyline requires line segments or a degree-one spline.".into()),
    }
}

fn distance_sq(point: Vec3, a: Vec3, b: Vec3) -> f64 {
    let direction = b - a;
    let length = direction.length_sq();
    if length == 0.0 {
        return (point - a).length_sq();
    }
    let along = ((point - a).dot(direction) / length).clamp(0.0, 1.0);
    (point - a - direction * along).length_sq()
}

impl Curve {
    /// Simplify a linear path within the distance tolerance, keeping its closure.
    pub fn reduce_polyline(&self, tolerance: f64) -> Result<Self, String> {
        if !(0.0..=1.0e9).contains(&tolerance) {
            return Err("ReducePolyline needs a tolerance from 0 to 1e9 model units.".into());
        }
        let mut vertices = Vec::new();
        append_vertices(self, &mut vertices)?;
        let closed = self.is_closed();
        if closed && vertices.first() == vertices.last() {
            vertices.pop();
        }
        let minimum = if closed { 3 } else { 2 };
        if vertices.len() < minimum {
            return Err("ReducePolyline needs enough distinct vertices to define the path.".into());
        }
        if matches!(self, Curve::Line { .. }) {
            return Ok(self.clone());
        }

        let mut anchors = vec![0];
        if closed || vertices.first() == vertices.last() {
            let first = vertices[0];
            let opposite = (1..vertices.len())
                .max_by(|&a, &b| {
                    (vertices[a] - first)
                        .length_sq()
                        .total_cmp(&(vertices[b] - first).length_sq())
                })
                .expect("at least two vertices");
            anchors.push(opposite);
            if closed {
                let second = vertices[opposite];
                let direction = second - first;
                let third = (1..vertices.len())
                    .filter(|&index| index != opposite)
                    .max_by(|&a, &b| {
                        (vertices[a] - first)
                            .cross(direction)
                            .length_sq()
                            .total_cmp(&(vertices[b] - first).cross(direction).length_sq())
                    })
                    .expect("at least three vertices");
                if (vertices[third] - first).cross(direction) == Vec3::ZERO {
                    return Err("ReducePolyline needs a closed path with at least three noncollinear vertices.".into());
                }
                anchors.push(third);
                anchors.sort_unstable();
                vertices.push(first);
            }
        }
        anchors.push(vertices.len() - 1);
        let mut keep = vec![false; vertices.len()];
        for &anchor in &anchors {
            keep[anchor] = true;
        }
        let mut pending: Vec<_> = anchors.windows(2).map(|pair| (pair[0], pair[1])).collect();
        let mut budget = MAX_COMPARISONS;
        let tolerance_sq = tolerance * tolerance;
        while let Some((start, end)) = pending.pop() {
            budget = budget
                .checked_sub(end - start - 1)
                .ok_or("ReducePolyline exceeded its distance comparison limit.")?;
            let mut split = None;
            let mut deviation = tolerance_sq;
            for (offset, &point) in vertices[start + 1..end].iter().enumerate() {
                let distance = distance_sq(point, vertices[start], vertices[end]);
                if distance > deviation {
                    deviation = distance;
                    split = Some(start + 1 + offset);
                }
            }
            if let Some(index) = split {
                keep[index] = true;
                pending.extend([(start, index), (index, end)]);
            }
        }
        if closed {
            vertices.pop();
        }
        let points = vertices
            .into_iter()
            .zip(keep)
            .filter_map(|(point, keep)| keep.then_some(point))
            .collect();
        Ok(Curve::Polyline { points, closed })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NurbsCurve;

    fn p(x: f64, y: f64) -> Vec3 {
        Vec3::new(x, y, 0.0)
    }

    #[test]
    fn removes_vertices_within_tolerance_and_keeps_open_endpoints() {
        let source = Curve::Polyline {
            points: vec![p(0.0, 0.0), p(1.0, 0.03), p(2.0, 0.0), p(2.0, 2.0)],
            closed: false,
        };
        let Curve::Polyline { points, closed } = source.reduce_polyline(0.1).unwrap() else {
            panic!("expected a polyline");
        };
        assert_eq!(points, [p(0.0, 0.0), p(2.0, 0.0), p(2.0, 2.0)]);
        assert!(!closed);
    }

    #[test]
    fn closed_loop_keeps_its_seam_and_three_noncollinear_vertices() {
        let source = Curve::Polyline {
            points: vec![
                p(0.0, 0.0),
                p(2.0, 0.0),
                p(4.0, 0.0),
                p(4.0, 4.0),
                p(0.0, 4.0),
            ],
            closed: true,
        };
        let Curve::Polyline { points, closed } = source.reduce_polyline(100.0).unwrap() else {
            panic!("expected a polyline");
        };
        assert!(closed);
        assert_eq!(points.len(), 3);
        assert_eq!(points[0], p(0.0, 0.0));
        assert_ne!(
            (points[1] - points[0]).cross(points[2] - points[0]),
            Vec3::ZERO
        );
    }

    #[test]
    fn evaluates_linear_splines_at_each_active_span_boundary() {
        let points = [p(0.0, 0.0), p(1.0, 0.0), p(2.0, 0.0), p(2.0, 2.0)];
        let source = Curve::Nurbs(NurbsCurve::from_points(&points, 1, false).unwrap());
        let expected = Curve::Polyline {
            points: vec![points[0], points[2], points[3]],
            closed: false,
        };
        assert_eq!(source.reduce_polyline(0.1).unwrap(), expected);
    }
}
