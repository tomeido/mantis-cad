use super::{
    clip_segment_depth, viewport_curve_points, SceneGeom, SurfaceDisplay, ViewportPanel,
    ViewportProjection, ZFAR, ZNEAR,
};
use mantis_graph::NodeId;
use mantis_kernel::Vec3;
use std::collections::{BTreeMap, BTreeSet};

type Point = [f64; 2];
type Segment = [Point; 2];
const EPS: f64 = 1e-9;

fn difference(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn cross(a: Point, b: Point) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn along([a, b]: Segment, t: f64) -> Point {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

fn edges(points: &[Point]) -> impl Iterator<Item = Segment> + '_ {
    points
        .iter()
        .copied()
        .zip(points.iter().copied().cycle().skip(1))
        .map(|(a, b)| [a, b])
}

fn doubled_area(points: &[Point]) -> f64 {
    let Some(&origin) = points.first() else {
        return 0.0;
    };
    edges(points)
        .map(|[a, b]| cross(difference(a, origin), difference(b, origin)))
        .sum()
}

fn on_segment(point: Point, [a, b]: Segment) -> bool {
    let edge = difference(b, a);
    let from_start = difference(point, a);
    let length = dot(edge, edge).sqrt();
    if length <= EPS {
        return dot(from_start, from_start) <= EPS * EPS;
    }
    let along = dot(from_start, edge) / length;
    cross(from_start, edge).abs() <= EPS * length && (-EPS..=length + EPS).contains(&along)
}

/// Parameters on the first segment at which the two segments touch or overlap.
fn intersections([a, b]: Segment, [c, d]: Segment) -> Option<[f64; 2]> {
    let first = difference(b, a);
    let second = difference(d, c);
    let offset = difference(c, a);
    let first_squared = dot(first, first);
    if first_squared <= EPS * EPS {
        return on_segment(a, [c, d]).then_some([0.0, 0.0]);
    }
    let determinant = cross(first, second);
    let first_length = first_squared.sqrt();
    if determinant.abs() <= EPS * first_length * dot(second, second).sqrt() {
        if cross(offset, first).abs() > EPS * first_length {
            return None;
        }
        let t0 = dot(offset, first) / first_squared;
        let t1 = dot(difference(d, a), first) / first_squared;
        let start = t0.min(t1).max(0.0);
        let end = t0.max(t1).min(1.0);
        return (start <= end + EPS).then_some([start.clamp(0.0, 1.0), end.clamp(0.0, 1.0)]);
    }
    let t = cross(offset, second) / determinant;
    let u = cross(offset, first) / determinant;
    if (-EPS..=1.0 + EPS).contains(&t) && (-EPS..=1.0 + EPS).contains(&u) {
        let t = t.clamp(0.0, 1.0);
        Some([t, t])
    } else {
        None
    }
}

#[derive(Clone, Copy)]
struct Coverage {
    inside: bool,
    touches: bool,
}

impl Coverage {
    const OUTSIDE: Self = Self {
        inside: false,
        touches: false,
    };

    fn combine(self, other: Self) -> Self {
        Self {
            inside: self.inside && other.inside,
            touches: self.touches || other.touches,
        }
    }
}

struct Boundary {
    points: Vec<Point>,
    min: Point,
    max: Point,
}

impl Boundary {
    fn new(mut points: Vec<Point>) -> Option<Self> {
        points.dedup_by(|a, b| on_segment(*a, [*b, *b]));
        if points
            .first()
            .zip(points.last())
            .is_some_and(|(&a, &b)| on_segment(a, [b, b]))
        {
            points.pop();
        }
        let area = doubled_area(&points);
        if points.len() < 3 || !area.is_finite() || area.abs() <= EPS * EPS {
            return None;
        }
        let n = points.len();
        for (i, first) in edges(&points).enumerate() {
            for (j, second) in edges(&points).enumerate().skip(i + 2) {
                if (i != 0 || j != n - 1) && intersections(first, second).is_some() {
                    return None;
                }
            }
        }
        let mut min = points[0];
        let mut max = points[0];
        for &[x, y] in &points {
            min = [min[0].min(x), min[1].min(y)];
            max = [max[0].max(x), max[1].max(y)];
        }
        Some(Self { points, min, max })
    }

    fn overlaps(&self, points: &[Point]) -> bool {
        for axis in 0..2 {
            if points.iter().all(|p| p[axis] < self.min[axis] - EPS)
                || points.iter().all(|p| p[axis] > self.max[axis] + EPS)
            {
                return false;
            }
        }
        true
    }

    fn contains(&self, point: Point) -> bool {
        if !self.overlaps(&[point]) {
            return false;
        }
        let mut inside = false;
        for [a, b] in edges(&self.points) {
            if on_segment(point, [a, b]) {
                return true;
            }
            if (a[1] > point[1]) != (b[1] > point[1]) {
                let x = a[0] + (point[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
                inside ^= point[0] < x;
            }
        }
        inside
    }

    fn segment(&self, segment: Segment) -> Coverage {
        if !self.overlaps(&segment) {
            return Coverage::OUTSIDE;
        }
        let [first_inside, last_inside] = segment.map(|point| self.contains(point));
        let mut hits: Vec<f64> = edges(&self.points)
            .filter_map(|edge| intersections(segment, edge))
            .flatten()
            .collect();
        let touches = first_inside || last_inside || !hits.is_empty();
        let inside = first_inside && last_inside && {
            hits.extend([0.0, 1.0]);
            hits.sort_unstable_by(f64::total_cmp);
            // Endpoints alone are insufficient for a concave boundary.
            hits.windows(2)
                .all(|pair| self.contains(along(segment, (pair[0] + pair[1]) * 0.5)))
        };
        Coverage { inside, touches }
    }

    fn filled_polygon(&self, polygon: &[Point]) -> Coverage {
        if !self.overlaps(polygon) {
            return Coverage::OUTSIDE;
        }
        let mut result = edges(polygon)
            .map(|edge| self.segment(edge))
            .reduce(Coverage::combine)
            .unwrap_or(Coverage::OUTSIDE);
        if !result.touches {
            // A triangle may cover the boundary even when none of its edges touch it.
            result.touches = self
                .points
                .iter()
                .any(|point| inside_convex_polygon(*point, polygon));
        }
        result
    }
}

fn inside_convex_polygon(point: Point, polygon: &[Point]) -> bool {
    let mut positive = false;
    let mut negative = false;
    for [a, b] in edges(polygon) {
        let side = cross(difference(b, a), difference(point, a));
        positive |= side > EPS * EPS;
        negative |= side < -EPS * EPS;
        if positive && negative {
            return false;
        }
    }
    (positive || negative) && doubled_area(polygon).abs() > EPS * EPS
}

fn visible_point(projection: &ViewportProjection, world: Vec3) -> Option<Point> {
    projection
        .view_coordinates(world)
        .filter(|p| p.iter().all(|coordinate| coordinate.is_finite()))
}

fn projected_segment(projection: &ViewportProjection, [a, b]: [Vec3; 2]) -> Option<Segment> {
    let [a, b] = clip_segment_depth(a, b, projection.eye, projection.forward)?;
    Some([visible_point(projection, a)?, visible_point(projection, b)?])
}

fn clipped_face(projection: &ViewportProjection, points: [Vec3; 3]) -> Option<Vec<Point>> {
    let mut polygon = points.to_vec();
    for (plane, side) in [(ZNEAR, 1.0), (ZFAR, -1.0)] {
        let last = *polygon.last()?;
        let source = std::mem::take(&mut polygon);
        let mut a = last;
        let mut da = projection.depth(a);
        for b in source {
            let db = projection.depth(b);
            let inside_a = (da - plane) * side >= 0.0;
            let inside_b = (db - plane) * side >= 0.0;
            if inside_a != inside_b {
                polygon.push(a + (b - a) * ((plane - da) / (db - da)));
            }
            if inside_b {
                polygon.push(b);
            }
            a = b;
            da = db;
        }
    }
    if polygon.len() < 2 {
        return None;
    }
    polygon
        .into_iter()
        .map(|point| visible_point(projection, point))
        .collect()
}

fn geometry_coverage(
    boundary: &Boundary,
    projection: &ViewportProjection,
    geom: &SceneGeom,
    display: SurfaceDisplay,
) -> Option<Coverage> {
    match geom {
        SceneGeom::Point(point)
        | SceneGeom::AnnotationDot(mantis_graph::AnnotationDot { anchor: point, .. }) => {
            let inside = boundary.contains(visible_point(projection, *point)?);
            Some(Coverage {
                inside,
                touches: inside,
            })
        }
        SceneGeom::Curve(curve) => {
            let mut points = viewport_curve_points(curve);
            if curve.is_closed() {
                points.push(*points.first()?);
            }
            points
                .windows(2)
                .filter_map(|pair| {
                    projected_segment(projection, [pair[0], pair[1]])
                        .map(|segment| boundary.segment(segment))
                })
                .reduce(Coverage::combine)
        }
        SceneGeom::AlignedDimension(dimension) => dimension
            .segments()
            .into_iter()
            .filter_map(|segment| projected_segment(projection, segment))
            .map(|segment| boundary.segment(segment))
            .reduce(Coverage::combine),
        SceneGeom::RadialDimension(dimension) => dimension
            .segments()
            .into_iter()
            .filter_map(|segment| projected_segment(projection, segment))
            .map(|segment| boundary.segment(segment))
            .reduce(Coverage::combine),
        SceneGeom::OrdinateDimension(dimension) => dimension
            .segments()
            .filter_map(|segment| projected_segment(projection, segment))
            .map(|segment| boundary.segment(segment))
            .reduce(Coverage::combine),
        SceneGeom::AngularDimension(dimension) => dimension
            .segments()
            .filter_map(|segment| projected_segment(projection, segment))
            .map(|segment| boundary.segment(segment))
            .reduce(Coverage::combine),
        SceneGeom::LeaderAnnotation(leader) => leader
            .segments()
            .filter_map(|segment| projected_segment(projection, segment))
            .map(|segment| boundary.segment(segment))
            .reduce(Coverage::combine),
        SceneGeom::PlanarText(text) => {
            let [a, b, c, d] = text.layout_corners();
            [[a, b, c], [a, c, d]]
                .into_iter()
                .filter_map(|triangle| clipped_face(projection, triangle))
                .map(|polygon| boundary.filled_polygon(&polygon))
                .reduce(Coverage::combine)
        }
        SceneGeom::Mesh(mesh) => mesh
            .indices
            .iter()
            .filter_map(|&[a, b, c]| {
                let points = [
                    *mesh.positions.get(a as usize)?,
                    *mesh.positions.get(b as usize)?,
                    *mesh.positions.get(c as usize)?,
                ];
                if !points.iter().all(|point| point.is_finite()) {
                    return None;
                }
                if display == SurfaceDisplay::Wireframe {
                    let [a, b, c] = points;
                    return [[a, b], [b, c], [c, a]]
                        .into_iter()
                        .filter_map(|edge| {
                            projected_segment(projection, edge)
                                .map(|segment| boundary.segment(segment))
                        })
                        .reduce(Coverage::combine);
                }
                if let [Some(a), Some(b), Some(c)] =
                    points.map(|point| visible_point(projection, point))
                {
                    return Some(boundary.filled_polygon(&[a, b, c]));
                }
                clipped_face(projection, points).map(|polygon| boundary.filled_polygon(&polygon))
            })
            .reduce(Coverage::combine),
    }
}

enum SelectionMode {
    Window,
    Crossing,
    InvertWindow,
    InvertCrossing,
}

impl SelectionMode {
    fn parse(args: &[&str]) -> Result<Self, String> {
        match args {
            [] => Ok(Self::Window),
            [arg] if arg.eq_ignore_ascii_case("window") => Ok(Self::Window),
            [arg] if arg.eq_ignore_ascii_case("crossing") => Ok(Self::Crossing),
            [arg] if arg.eq_ignore_ascii_case("invertwindow") => Ok(Self::InvertWindow),
            [arg] if arg.eq_ignore_ascii_case("invertcrossing") => Ok(Self::InvertCrossing),
            _ => Err("Use SelBoundary Window, Crossing, InvertWindow, or InvertCrossing.".into()),
        }
    }

    fn matches(&self, result: Coverage) -> bool {
        match self {
            Self::Window => result.inside,
            Self::Crossing => result.touches,
            Self::InvertWindow => !result.touches,
            Self::InvertCrossing => !result.inside,
        }
    }
}

impl ViewportPanel {
    pub(crate) fn select_curve_boundary(
        &self,
        selection: &BTreeSet<NodeId>,
        args: &[&str],
    ) -> Result<BTreeSet<NodeId>, String> {
        let mode = SelectionMode::parse(args)?;
        let mut selected = self
            .scene
            .iter()
            .filter(|item| !item.locked && selection.contains(&item.node));
        let boundary = selected
            .next()
            .filter(|_| selection.len() == 1 && selected.next().is_none());
        let Some((id, SceneGeom::Curve(curve))) = boundary.map(|item| (item.node, &item.geom))
        else {
            return Err("Select one visible closed curve for SelBoundary.".into());
        };
        if !curve.is_closed() {
            return Err("Select a closed curve for SelBoundary.".into());
        }
        let projection = ViewportProjection::new(&self.camera, egui::Rect::ZERO);
        let points: Option<Vec<_>> = viewport_curve_points(curve)
            .into_iter()
            .map(|p| visible_point(&projection, p))
            .collect();
        let boundary = points
            .and_then(Boundary::new)
            .ok_or("The curve must project to a simple closed boundary in the active view.")?;
        let mut objects = BTreeMap::new();
        for item in self
            .scene
            .iter()
            .filter(|item| item.node != id && !item.locked)
        {
            if let Some(relation) =
                geometry_coverage(&boundary, &projection, &item.geom, self.surface_display)
            {
                let group = objects.entry(item.node).or_insert(relation);
                *group = group.combine(relation);
            }
        }
        Ok(objects
            .into_iter()
            .filter_map(|(node, relation)| mode.matches(relation).then_some(node))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::{CameraView, SceneItem};
    use mantis_kernel::{Curve, Mesh, Plane};
    use std::sync::Arc;

    #[test]
    fn concave_boundary_checks_the_entire_segment() {
        let boundary = Boundary::new(vec![
            [0.0, 0.0],
            [3.0, 0.0],
            [3.0, 1.0],
            [1.0, 1.0],
            [1.0, 3.0],
            [0.0, 3.0],
        ])
        .unwrap();
        let crossing = boundary.segment([[0.5, 2.5], [2.5, 0.5]]);
        assert!(crossing.touches && !crossing.inside);
        let on_boundary = boundary.segment([[0.0, 0.0], [0.0, 2.0]]);
        assert!(on_boundary.touches && on_boundary.inside);
        let containing_triangle =
            boundary.filled_polygon(&[[-10.0, -10.0], [10.0, -10.0], [0.0, 10.0]]);
        assert!(containing_triangle.touches && !containing_triangle.inside);
        assert!(Boundary::new(vec![[0.0, 0.0], [3.0, 3.0], [0.0, 4.0], [3.0, 0.0]]).is_none());
    }

    #[test]
    fn curve_boundary_filters_projected_points_curves_and_mesh_faces() {
        let vertex = |x, y| Vec3::new(x, y, 0.0);
        let geometry = [
            (
                NodeId(1),
                SceneGeom::Curve(Arc::new(Curve::Polyline {
                    points: vec![
                        vertex(0.0, 0.0),
                        vertex(4.0, 0.0),
                        vertex(4.0, 4.0),
                        vertex(0.0, 4.0),
                    ],
                    closed: true,
                })),
                false,
            ),
            (NodeId(2), SceneGeom::Point(vertex(1.0, 1.0)), false),
            (NodeId(3), SceneGeom::Point(vertex(7.0, 0.0)), false),
            (
                NodeId(4),
                SceneGeom::Curve(Arc::new(Curve::Line {
                    a: vertex(-1.0, 2.0),
                    b: vertex(5.0, 2.0),
                })),
                false,
            ),
            (NodeId(5), SceneGeom::Point(vertex(1.0, 3.0)), true),
            (
                NodeId(6),
                SceneGeom::Mesh(Arc::new(Mesh::box_mesh(&Plane::world_xy(), 8.0, 8.0, 1.0))),
                false,
            ),
        ];
        let mut viewport = ViewportPanel::new();
        viewport.camera.view = CameraView::Top;
        viewport.scene = geometry
            .into_iter()
            .map(|(node, geom, locked)| SceneItem { node, geom, locked })
            .collect();
        let selected = BTreeSet::from([NodeId(1)]);
        assert_eq!(
            viewport.select_curve_boundary(&selected, &[]).unwrap(),
            BTreeSet::from([NodeId(2)])
        );
        assert_eq!(
            viewport
                .select_curve_boundary(&selected, &["Crossing"])
                .unwrap(),
            BTreeSet::from([NodeId(2), NodeId(4), NodeId(6)])
        );
        assert_eq!(
            viewport
                .select_curve_boundary(&selected, &["InvertWindow"])
                .unwrap(),
            BTreeSet::from([NodeId(3)])
        );
        assert_eq!(
            viewport
                .select_curve_boundary(&selected, &["InvertCrossing"])
                .unwrap(),
            BTreeSet::from([NodeId(3), NodeId(4), NodeId(6)])
        );
        assert!(viewport
            .select_curve_boundary(&BTreeSet::from([NodeId(4)]), &[])
            .is_err());
    }
}
