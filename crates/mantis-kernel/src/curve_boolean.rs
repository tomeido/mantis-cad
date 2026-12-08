use super::profile_points;
use super::regions::{cross, edges, on_plane, profile_plane};
use crate::{Curve, Vec3};
use i_overlay::core::{fill_rule::FillRule, overlay_rule::OverlayRule};
use i_overlay::float::single::SingleFloatOverlay;

const MAX_BOUNDARIES: usize = 32;
const MAX_VERTICES: usize = 4096;
const MAX_RESULT_VERTICES: usize = 16384;
const PICK_EPSILON: f64 = 1e-10;
const OVERLAY_EPSILON: f64 = 1e-11;

type Point = [f64; 2];
type Ring = Vec<Point>;
type Shape = Vec<Ring>;
type Shapes = Vec<Shape>;

#[derive(Clone, Copy, Debug)]
pub enum CurveRegionOp {
    Union,
    Intersection,
    Difference,
    Pick(Vec3),
}

fn classify(point: Point, ring: &[Point]) -> Option<bool> {
    let [x, y] = point;
    let mut inside = false;
    for (a, b) in edges(ring) {
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let epsilon = PICK_EPSILON;
        if cross(a, b, point).abs() <= epsilon * dx.hypot(dy)
            && x >= a[0].min(b[0]) - epsilon
            && x <= a[0].max(b[0]) + epsilon
            && y >= a[1].min(b[1]) - epsilon
            && y <= a[1].max(b[1]) + epsilon
        {
            return None;
        }
        if (a[1] > y) != (b[1] > y) && x < a[0] + dx * (y - a[1]) / dy {
            inside = !inside;
        }
    }
    Some(inside)
}

fn combine(result: &Shapes, ring: &Ring, rule: OverlayRule) -> Result<Shapes, String> {
    let mut shapes = result.overlay_as::<i64>(ring, rule, FillRule::EvenOdd);
    if shapes.iter().flatten().map(Vec::len).sum::<usize>() > MAX_RESULT_VERTICES {
        return Err("CurveBoolean produced too many vertices.".into());
    }
    // Rotating points into a common frame can turn shared straight segments
    // into nearly coincident edges. Remove the numerical spikes they create.
    shapes.retain_mut(|shape| {
        for ring in shape.iter_mut() {
            simplify_ring(ring);
        }
        if shape.first().is_none_or(|ring| ring.len() < 3) {
            return false;
        }
        shape.retain(|ring| ring.len() >= 3);
        true
    });
    Ok(shapes)
}

fn simplify_ring(ring: &mut Ring) {
    let distance = |[x, y]: Point, [u, v]: Point| (x - u).hypot(y - v);
    loop {
        let original_count = ring.len();
        ring.dedup_by(|a, b| distance(*a, *b) <= OVERLAY_EPSILON);
        if ring.len() > 1 && distance(ring[0], ring[ring.len() - 1]) <= OVERLAY_EPSILON {
            ring.pop();
        }
        let count = ring.len();
        if count < 3 {
            return;
        }
        let simplified: Ring = (0..count)
            .filter_map(|index| {
                let a = ring[(index + count - 1) % count];
                let b = ring[index];
                let c = ring[(index + 1) % count];
                let length = distance(a, b).max(distance(b, c));
                (cross(a, b, c).abs() > length * OVERLAY_EPSILON).then_some(b)
            })
            .collect();
        if simplified.len() == original_count {
            return;
        }
        *ring = simplified;
    }
}

fn region_at(rings: Vec<Ring>, point: Point) -> Result<Shapes, String> {
    let mut covering = Vec::new();
    let mut other = Vec::new();
    for ring in rings {
        match classify(point, &ring) {
            Some(true) => covering.push(ring),
            Some(false) => other.push(ring),
            None => return Err("Choose a point inside a region, clear of its boundaries.".into()),
        }
    }
    let mut covering = covering.into_iter();
    let first = covering
        .next()
        .ok_or("The point is outside the selected regions.")?;
    let mut result = vec![vec![first]];
    for ring in covering {
        result = combine(&result, &ring, OverlayRule::Intersect)?;
    }
    for ring in other {
        result = combine(&result, &ring, OverlayRule::Difference)?;
    }
    result.retain(|shape| {
        shape.split_first().is_some_and(|(outer, holes)| {
            classify(point, outer) == Some(true)
                && holes
                    .iter()
                    .all(|hole| classify(point, hole) == Some(false))
        })
    });
    Ok(result)
}

/// Combine closed coplanar profiles. The first profile is the subject of
/// Difference. Openings are returned as separate, oppositely wound loops.
pub fn curve_boolean(
    boundaries: &[Curve],
    operation: CurveRegionOp,
    segments: usize,
) -> Result<Vec<Curve>, String> {
    if !(2..=MAX_BOUNDARIES).contains(&boundaries.len()) || !(3..=2048).contains(&segments) {
        return Err("CurveBoolean needs 2 to 32 boundaries and 3 to 2048 segments.".into());
    }
    let mut profiles = Vec::with_capacity(boundaries.len());
    let mut vertex_count = 0;
    for boundary in boundaries {
        let (points, closed) = profile_points(boundary, segments);
        vertex_count += points.len();
        if !closed || points.len() < 3 || points.iter().any(|point| !point.is_finite()) {
            return Err("CurveBoolean requires closed finite curves.".into());
        }
        if vertex_count > MAX_VERTICES {
            return Err(format!(
                "CurveBoolean accepts at most {MAX_VERTICES} vertices."
            ));
        }
        profiles.push(points);
    }
    let (plane, scale) =
        profile_plane(&profiles[0]).ok_or("CurveBoolean requires nondegenerate planar curves.")?;
    if profiles
        .iter()
        .any(|points| !on_plane(points, &plane, scale))
    {
        return Err("CurveBoolean requires curves on the same plane.".into());
    }
    let project = |point| {
        let local: Vec3 = point - plane.origin;
        [local.dot(plane.x_axis), local.dot(plane.y_axis)]
    };
    let mut rings: Vec<Ring> = profiles
        .into_iter()
        .map(|points| points.into_iter().map(project).collect())
        .collect();
    let extent = rings
        .iter()
        .flatten()
        .flatten()
        .fold(0.0_f64, |extent, coordinate| extent.max(coordinate.abs()));
    if !extent.is_finite() || extent == 0.0 {
        return Err("CurveBoolean coordinates exceed the supported range.".into());
    }
    for ring in &mut rings {
        for [x, y] in ring.iter_mut() {
            *x /= extent;
            *y /= extent;
        }
        ring.dedup();
        if ring.first() == ring.last() {
            ring.pop();
        }
        if ring.len() < 3 {
            return Err("CurveBoolean needs at least three distinct points per boundary.".into());
        }
        let [origin_x, origin_y] = ring[0];
        let size = ring
            .iter()
            .map(|[x, y]| (x - origin_x).abs().max((y - origin_y).abs()))
            .fold(0.0_f64, f64::max);
        let local: Ring = ring
            .iter()
            .map(|[x, y]| [(x - origin_x) / size, (y - origin_y) / size])
            .collect();
        if crate::area::boundary_crosses(&local) {
            return Err("CurveBoolean needs simple boundaries with no self intersections.".into());
        }
        let area = edges(&local)
            .map(|(a, b)| cross([0.0, 0.0], a, b))
            .sum::<f64>();
        if !area.is_finite() || area.abs() <= 1e-12 {
            return Err("CurveBoolean found a boundary with zero area.".into());
        }
    }
    let shapes = if let CurveRegionOp::Pick(point) = operation {
        if !point.is_finite() || !on_plane(&[point], &plane, scale) {
            return Err("The region point must lie on the curves’ plane.".into());
        }
        let [x, y] = project(point);
        region_at(rings, [x / extent, y / extent])?
    } else {
        let rule = match operation {
            CurveRegionOp::Union => OverlayRule::Union,
            CurveRegionOp::Intersection => OverlayRule::Intersect,
            CurveRegionOp::Difference => OverlayRule::Difference,
            CurveRegionOp::Pick(_) => unreachable!(),
        };
        let mut rings = rings.into_iter();
        let mut result = vec![vec![rings.next().unwrap()]];
        for ring in rings {
            result = combine(&result, &ring, rule)?;
        }
        result
    };
    let mut output = Vec::new();
    for ring in shapes.into_iter().flatten() {
        let points: Vec<_> = ring
            .into_iter()
            .map(|[x, y]| plane.point_at(x * extent, y * extent))
            .collect();
        if points.iter().any(|point| !point.is_finite()) {
            return Err("CurveBoolean coordinates exceed the supported range.".into());
        }
        output.push(Curve::Polyline {
            points,
            closed: true,
        });
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ops::planar_regions, Plane};

    fn rectangle(plane: Plane, x: f64, y: f64, width: f64, height: f64) -> Curve {
        Curve::Polyline {
            points: [
                [x, y],
                [x + width, y],
                [x + width, y + height],
                [x, y + height],
            ]
            .into_iter()
            .map(|[u, v]| plane.point_at(u, v))
            .collect(),
            closed: true,
        }
    }

    #[test]
    fn combines_offset_profiles_and_retains_holes_on_a_tilted_plane() {
        let plane = Plane::from_normal(Vec3::new(30.0, -4.0, 9.0), Vec3::new(1.0, 2.0, 3.0));
        let a = rectangle(plane, 0.0, 0.0, 4.0, 4.0);
        let b = rectangle(plane, 2.0, 0.0, 4.0, 4.0).reversed().unwrap();
        for (operation, area) in [
            (CurveRegionOp::Union, 24.0),
            (CurveRegionOp::Intersection, 8.0),
            (CurveRegionOp::Difference, 8.0),
        ] {
            let curves = curve_boolean(&[a.clone(), b.clone()], operation, 32).unwrap();
            assert_eq!(curves.len(), 1);
            assert!((planar_regions(&curves, 32).unwrap()[0].area() - area).abs() < 1e-9);
        }
        let inside = rectangle(plane, 1.0, 1.0, 2.0, 2.0);
        let curves = curve_boolean(&[a, inside], CurveRegionOp::Difference, 32).unwrap();
        assert_eq!(curves.len(), 2);
        assert!((planar_regions(&curves, 32).unwrap()[0].area() - 12.0).abs() < 1e-9);
    }

    #[test]
    fn pick_keeps_only_the_connected_region_containing_the_point() {
        let plane = Plane::world_xy();
        let input = [
            rectangle(plane, 0.0, 0.0, 8.0, 4.0),
            rectangle(plane, 2.0, -1.0, 1.0, 6.0),
        ];
        let curves =
            curve_boolean(&input, CurveRegionOp::Pick(plane.point_at(1.0, 2.0)), 32).unwrap();
        assert_eq!(curves.len(), 1);
        assert!((planar_regions(&curves, 32).unwrap()[0].area() - 8.0).abs() < 1e-9);
        assert!(curve_boolean(&input, CurveRegionOp::Pick(plane.point_at(2.0, 2.0)), 32).is_err());
        assert!(curve_boolean(&input, CurveRegionOp::Pick(Vec3::new(1.0, 2.0, 1.0)), 32).is_err());
        let raised = rectangle(Plane::world_xy_at(Vec3::Z), 1.0, 1.0, 2.0, 2.0);
        assert!(curve_boolean(&[input[0].clone(), raised], CurveRegionOp::Union, 32).is_err());
    }
}
