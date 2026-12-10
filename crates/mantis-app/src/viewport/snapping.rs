use super::clipping;
use super::curve_snap::{angle_on_arc, CurveSnap};
use super::{
    clip_segment_depth, mesh_edges, screen_segment_fraction, screen_segment_hit, SceneGeom,
    SceneItem, ViewportProjection,
};
use mantis_kernel::{Curve, Plane, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::f64::consts::{FRAC_PI_2, PI};

pub(super) const SNAP_DISTANCE: f32 = 9.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Snap {
    #[default]
    Off,
    Grid,
    Endpoints,
    Midpoints,
    Centers,
    Quadrants,
    Vertices,
    MeshEdges,
    Intersections,
    NearCurves,
    Perpendicular,
    Tangent,
}

impl Snap {
    pub const MODES: [Self; 11] = [
        Self::Grid,
        Self::Endpoints,
        Self::Midpoints,
        Self::Centers,
        Self::Quadrants,
        Self::Vertices,
        Self::MeshEdges,
        Self::Intersections,
        Self::NearCurves,
        Self::Perpendicular,
        Self::Tangent,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Grid => "Grid",
            Self::Endpoints => "Points and curve endpoints",
            Self::Midpoints => "Curve midpoints",
            Self::Centers => "Curve centers",
            Self::Quadrants => "Curve quadrants",
            Self::Vertices => "Mesh vertices",
            Self::MeshEdges => "Near mesh edges",
            Self::Intersections => "Curve intersections",
            Self::NearCurves => "Near curves",
            Self::Perpendicular => "Perpendicular to curves",
            Self::Tangent => "Tangent to curves",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Off => "Snap off",
            Self::Grid => "Snap to grid",
            Self::Endpoints => "Snap to endpoints",
            Self::Midpoints => "Snap to midpoints",
            Self::Centers => "Snap to centers",
            Self::Quadrants => "Snap to quadrants",
            Self::Vertices => "Snap to mesh vertices",
            Self::MeshEdges => "Snap to mesh edges",
            Self::Intersections => "Snap to intersections",
            Self::NearCurves => "Snap along curves",
            Self::Perpendicular => "Snap perpendicular to curves",
            Self::Tangent => "Snap tangent to curves",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Vec<Snap>", into = "Vec<Snap>")]
pub(super) struct SnapModes(u16);

impl SnapModes {
    pub fn is_empty(&self) -> bool {
        self.0 == 0
    }

    pub fn contains(self, mode: Snap) -> bool {
        self.0 & (1 << mode as u16) != 0
    }

    pub fn set(&mut self, mode: Snap, enabled: bool) {
        if mode != Snap::Off {
            let bit = 1 << mode as u16;
            self.0 = (self.0 & !bit) | if enabled { bit } else { 0 };
        }
    }

    pub fn active(self) -> impl Iterator<Item = Snap> {
        Snap::MODES
            .into_iter()
            .filter(move |mode| self.contains(*mode))
    }
}

impl From<Vec<Snap>> for SnapModes {
    fn from(modes: Vec<Snap>) -> Self {
        let mut active = Self::default();
        for mode in modes {
            active.set(mode, true);
        }
        active
    }
}

impl From<SnapModes> for Vec<Snap> {
    fn from(modes: SnapModes) -> Self {
        modes.active().collect()
    }
}

pub(super) enum SnapTarget {
    Point { point: Vec3, guide: Vec<Vec3> },
    Segment([Vec3; 2]),
    Curve(CurveSnap),
}

impl SnapTarget {
    pub(super) fn point(point: Vec3) -> Self {
        Self::Point {
            point,
            guide: Vec::new(),
        }
    }

    fn on_curve(point: Vec3, curve: &Curve) -> Self {
        let mut guide = match curve {
            Curve::Line { a, b } => vec![*a, *b],
            Curve::Polyline { points, .. } => points.clone(),
            _ => curve.tessellate(32),
        };
        if curve.is_closed() && guide.first() != guide.last() {
            guide.push(guide[0]);
        }
        Self::Point { point, guide }
    }
}

pub(super) fn targets(mode: Snap, items: &[SceneItem], plane: Plane) -> Vec<SnapTarget> {
    if mode == Snap::Endpoints {
        return endpoint_targets(items);
    }
    if mode == Snap::Vertices {
        return mesh_vertex_targets(items);
    }
    if mode == Snap::MeshEdges {
        return mesh_edge_targets(items);
    }
    let mut targets = Vec::new();
    if matches!(mode, Snap::Off | Snap::Grid | Snap::Intersections) {
        return targets;
    }
    for item in items {
        match (mode, &item.geom) {
            (Snap::Midpoints, SceneGeom::Curve(curve)) => {
                if matches!(curve.as_ref(), Curve::Polyline { .. } | Curve::PolyCurve(_)) {
                    for segment in curve.exploded() {
                        add_midpoint(&mut targets, &segment);
                    }
                } else {
                    add_midpoint(&mut targets, curve);
                }
            }
            (Snap::Centers, SceneGeom::Curve(curve)) => {
                if let Some(center) = curve_center(curve) {
                    targets.push(SnapTarget::on_curve(center, curve));
                }
            }
            (Snap::Quadrants, SceneGeom::Curve(curve)) => add_quadrants(&mut targets, curve, plane),
            (Snap::NearCurves | Snap::Perpendicular | Snap::Tangent, SceneGeom::Curve(curve)) => {
                add_curve_targets(&mut targets, curve);
            }
            _ => {}
        }
    }
    targets
}

fn add_curve_targets(targets: &mut Vec<SnapTarget>, curve: &Curve) {
    match curve {
        Curve::Line { a, b } => targets.push(SnapTarget::Segment([*a, *b])),
        Curve::Polyline { points, closed } => {
            targets.extend(
                points
                    .windows(2)
                    .map(|pair| SnapTarget::Segment([pair[0], pair[1]])),
            );
            if let (true, [first, .., last]) = (*closed, points.as_slice()) {
                if first != last {
                    targets.push(SnapTarget::Segment([*last, *first]));
                }
            }
        }
        Curve::PolyCurve(polycurve) => {
            for segment in polycurve.segments() {
                add_curve_targets(targets, segment);
            }
        }
        _ => targets.push(SnapTarget::Curve(CurveSnap::new(curve.clone()))),
    }
}

fn endpoint_targets(items: &[SceneItem]) -> Vec<SnapTarget> {
    let mut targets = Vec::new();
    let mut seen = HashSet::new();
    let mut add = |point: Vec3| {
        if point.is_finite() && seen.insert(point_key(point)) {
            targets.push(SnapTarget::point(point));
        }
    };
    for item in items {
        match &item.geom {
            SceneGeom::Point(point) => add(*point),
            SceneGeom::AnnotationDot(dot) => add(dot.anchor),
            SceneGeom::AlignedDimension(dimension) => {
                add(dimension.start);
                add(dimension.end);
            }
            SceneGeom::RadialDimension(dimension) => {
                add(dimension.center);
                add(dimension.rim);
            }
            SceneGeom::OrdinateDimension(dimension) => {
                for point in dimension.points() {
                    add(point);
                }
            }
            SceneGeom::AngularDimension(dimension) => {
                add(dimension.apex);
                add(dimension.first);
                add(dimension.second);
            }
            SceneGeom::LeaderAnnotation(leader) => {
                leader.points().iter().copied().for_each(&mut add)
            }
            SceneGeom::PlanarText(text) => add(text.origin),
            SceneGeom::Curve(curve) => visit_endpoints(curve, &mut add),
            SceneGeom::Mesh(_) => {}
        }
    }
    targets
}

fn visit_endpoints(curve: &Curve, add: &mut impl FnMut(Vec3)) {
    match curve {
        Curve::Polyline { points, .. } => points.iter().copied().for_each(add),
        Curve::PolyCurve(curve) => {
            for segment in curve.segments() {
                visit_endpoints(segment, add);
            }
        }
        _ => {
            add(curve.point_at(0.0));
            if !curve.is_closed() {
                add(curve.point_at(1.0));
            }
        }
    }
}

fn mesh_vertex_targets(items: &[SceneItem]) -> Vec<SnapTarget> {
    let mut targets = Vec::new();
    let mut seen = HashSet::new();
    for item in items {
        let SceneGeom::Mesh(mesh) = &item.geom else {
            continue;
        };
        // A vertex belongs to the preview only when a valid mesh edge uses it.
        for index in mesh_edges(mesh).flat_map(|(a, b)| [a, b]) {
            let point = mesh.positions[index as usize];
            if !point.is_finite() {
                continue;
            }
            if seen.insert(point_key(point)) {
                targets.push(SnapTarget::point(point));
            }
        }
    }
    targets
}

pub(super) fn point_key(point: Vec3) -> [u64; 3] {
    [point.x, point.y, point.z].map(|value| if value == 0.0 { 0 } else { value.to_bits() })
}

fn mesh_edge_targets(items: &[SceneItem]) -> Vec<SnapTarget> {
    let mut seen = HashSet::new();
    let mut targets = Vec::new();
    for item in items {
        let SceneGeom::Mesh(mesh) = &item.geom else {
            continue;
        };
        for (a, b) in mesh_edges(mesh) {
            let edge = [mesh.positions[a as usize], mesh.positions[b as usize]];
            if !edge.iter().all(|point| point.is_finite()) {
                continue;
            }
            let mut key = edge.map(point_key);
            key.sort_unstable();
            if key[0] != key[1] && seen.insert(key) {
                targets.push(SnapTarget::Segment(edge));
            }
        }
    }
    targets
}

fn add_quadrants(targets: &mut Vec<SnapTarget>, curve: &Curve, plane: Plane) {
    let (center, axis_u, axis_v, interval, ellipse) = match curve {
        Curve::Circle { plane, radius } => (
            plane.origin,
            plane.x_axis * *radius,
            plane.y_axis * *radius,
            None,
            false,
        ),
        Curve::Arc {
            plane,
            radius,
            start_angle,
            end_angle,
        } => (
            plane.origin,
            plane.x_axis * *radius,
            plane.y_axis * *radius,
            Some([*start_angle, *end_angle]),
            false,
        ),
        Curve::Nurbs(spline) => {
            let Some((center, axis_u, axis_v)) = spline.exact_ellipse_axes() else {
                return;
            };
            (center, axis_u, axis_v, None, true)
        }
        Curve::PolyCurve(curve) => {
            for segment in curve.segments() {
                add_quadrants(targets, segment, plane);
            }
            return;
        }
        _ => return,
    };
    let scale = axis_u.length().max(axis_v.length());
    if !scale.is_finite()
        || scale <= mantis_kernel::math::EPS
        || interval.is_some_and(|[start, end]| {
            let sweep = end - start;
            !sweep.is_finite() || sweep.abs() <= mantis_kernel::math::EPS
        })
    {
        return;
    }
    let mut angles = Vec::with_capacity(8);
    for direction in [plane.x_axis, plane.y_axis] {
        let u = axis_u.dot(direction);
        let v = axis_v.dot(direction);
        if u.hypot(v) > scale * 1e-10 {
            let angle = v.atan2(u);
            angles.extend([angle, angle + PI]);
        }
    }
    if ellipse {
        angles.extend([0.0, FRAC_PI_2, PI, 3.0 * FRAC_PI_2]);
    }
    let mut quadrants = Vec::with_capacity(angles.len());
    for angle in angles {
        let angle = if let Some([start, end]) = interval {
            let Some(angle) = angle_on_arc(angle, start, end) else {
                continue;
            };
            angle
        } else {
            angle
        };
        let (sin, cos) = angle.sin_cos();
        let point = center + axis_u * cos + axis_v * sin;
        if point.is_finite()
            && quadrants
                .iter()
                .all(|other| point.distance(*other) > scale * 1e-10)
        {
            quadrants.push(point);
        }
    }
    targets.extend(quadrants.into_iter().map(SnapTarget::point));
}

fn add_midpoint(targets: &mut Vec<SnapTarget>, curve: &Curve) {
    if let Some(&midpoint) = curve.divide(2).get(1) {
        targets.push(SnapTarget::on_curve(midpoint, curve));
    }
}

fn curve_center(curve: &Curve) -> Option<Vec3> {
    match curve {
        Curve::Circle { plane, radius } | Curve::Arc { plane, radius, .. } if *radius > 0.0 => {
            Some(plane.origin)
        }
        Curve::Nurbs(spline) => spline.exact_ellipse_axes().map(|(center, _, _)| center),
        Curve::Polyline { points, .. } if curve.is_closed() => polyline_center(points),
        _ => None,
    }
}

fn polyline_center(mut points: &[Vec3]) -> Option<Vec3> {
    let origin = *points.first()?;
    let scale = points
        .iter()
        .map(|point| point.distance(origin))
        .fold(0.0, f64::max);
    let tolerance = scale * 1e-8;
    if scale <= 1e-9 || !scale.is_finite() {
        return None;
    }
    if points.last()?.distance(origin) <= tolerance && points.len() > 3 {
        points = &points[..points.len() - 1];
    }
    if points.len() < 3 {
        return None;
    }
    let direction = points
        .iter()
        .map(|point| *point - origin)
        .find(|direction| direction.length() > tolerance)?
        .normalized();
    let normal = points
        .iter()
        .map(|point| direction.cross((*point - origin) / scale))
        .find(|normal| normal.length() > 1e-8)?
        .normalized();
    let mut sum = Vec3::ZERO;
    for &point in points {
        let offset = point - origin;
        if !offset.is_finite() || offset.dot(normal).abs() > tolerance {
            return None;
        }
        sum = sum + offset;
    }
    Some(origin + sum / points.len() as f64)
}

pub(super) struct SnapMatch {
    pub point: Vec3,
    via_guide: bool,
    distance: f32,
    depth: f64,
}

pub(super) fn keep_closer(best: &mut Option<SnapMatch>, candidate: Option<SnapMatch>) {
    if let Some(candidate) = candidate {
        if best.as_ref().is_none_or(|previous| {
            (previous.via_guide && !candidate.via_guide)
                || (previous.via_guide == candidate.via_guide
                    && (candidate.distance < previous.distance - 0.1
                        || ((candidate.distance - previous.distance).abs() <= 0.1
                            && candidate.depth < previous.depth)))
        }) {
            *best = Some(candidate);
        }
    }
}

#[cfg(test)]
pub(super) fn nearest(
    project: &ViewportProjection,
    targets: &[SnapTarget],
    pointer: egui::Pos2,
) -> Option<Vec3> {
    closest(project, targets, pointer, None, &[]).map(|candidate| candidate.point)
}

#[derive(Clone, Copy)]
pub(super) enum CurveRelation {
    Perpendicular,
    Tangent,
}

#[cfg(test)]
pub(super) fn constrained_curve_point(
    project: &ViewportProjection,
    targets: &[SnapTarget],
    pointer: egui::Pos2,
    relation: CurveRelation,
    reference: Vec3,
) -> Option<Vec3> {
    closest(project, targets, pointer, Some((relation, reference)), &[])
        .map(|candidate| candidate.point)
}

pub(super) fn closest(
    project: &ViewportProjection,
    targets: &[SnapTarget],
    pointer: egui::Pos2,
    constraint: Option<(CurveRelation, Vec3)>,
    clipping: &[(Vec3, Vec3)],
) -> Option<SnapMatch> {
    let mut best = None;
    for target in targets {
        let (point, guide) = match target {
            SnapTarget::Point { point, guide } => (*point, guide.as_slice()),
            SnapTarget::Segment([start, end]) => {
                let point = match constraint {
                    Some((CurveRelation::Perpendicular, reference)) => {
                        let direction = *end - *start;
                        let parameter = (reference - *start).dot(direction) / direction.length_sq();
                        (0.0..=1.0)
                            .contains(&parameter)
                            .then(|| *start + direction * parameter)
                    }
                    Some((CurveRelation::Tangent, _)) => None,
                    None => clipping::clip_segment(clipping, *start, *end).and_then(|[a, b]| {
                        screen_segment_hit(project, pointer, a, b, SNAP_DISTANCE)
                    }),
                };
                let Some(point) = point else { continue };
                (point, &[][..])
            }
            SnapTarget::Curve(curve) => {
                let point = match constraint {
                    Some((CurveRelation::Perpendicular, reference)) => {
                        curve.perpendicular_point(project, pointer, reference)
                    }
                    Some((CurveRelation::Tangent, reference)) => {
                        curve.tangent_point(project, pointer, reference)
                    }
                    None => curve.point_near(project, pointer),
                };
                let Some(point) = point else { continue };
                (point, &[][..])
            }
        };
        if !clipping::includes_point(clipping, point)
            || constraint.is_some_and(|(_, reference)| reference.distance(point) <= 1e-9)
        {
            continue;
        }
        let Some(screen) = project.point(point) else {
            continue;
        };
        let point_distance = screen.distance(pointer);
        let by_guide = point_distance > SNAP_DISTANCE;
        let distance = if by_guide {
            guide
                .windows(2)
                .filter_map(|pair| {
                    let [a, b] = clipping::clip_segment(clipping, pair[0], pair[1])?;
                    let [a, b] = clip_segment_depth(a, b, project.eye, project.forward)?;
                    let start = project.point(a)?;
                    let edge = project.point(b)? - start;
                    let t = screen_segment_fraction(pointer, start, edge);
                    Some((start + edge * t).distance(pointer))
                })
                .fold(f32::INFINITY, f32::min)
        } else {
            point_distance
        };
        let depth = project.depth(point);
        if distance <= SNAP_DISTANCE {
            keep_closer(
                &mut best,
                Some(SnapMatch {
                    point,
                    via_guide: by_guide,
                    distance,
                    depth,
                }),
            );
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::{Camera, CameraView};
    use mantis_graph::NodeId;
    use mantis_kernel::polycurve::PolyCurve;
    use mantis_kernel::Plane;
    use std::sync::Arc;

    #[test]
    fn near_curve_snap_evaluates_the_curved_geometry_and_the_closed_polyline_edge() {
        let camera = Camera {
            view: CameraView::Top,
            ..Camera::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let project = ViewportProjection::new(&camera, rect);
        let circle_plane = Plane::world_xy_at(Vec3::new(0.0, 0.0, 2.0));
        let circle = Curve::Circle {
            plane: circle_plane,
            radius: 3.0,
        };
        let circle_point = circle.point_at(0.107);
        let projected = project.point(circle_point).unwrap();
        let radial = (projected - project.point(circle_plane.origin).unwrap()).normalized();
        let polyline = Curve::Polyline {
            points: vec![
                Vec3::new(4.0, 3.0, 6.0),
                Vec3::new(6.0, 3.0, 6.0),
                Vec3::new(6.0, 5.0, 6.0),
                Vec3::new(4.0, 5.0, 6.0),
            ],
            closed: true,
        };
        let items = [
            SceneItem {
                locked: false,
                node: NodeId(1),
                geom: SceneGeom::Curve(Arc::new(circle)),
            },
            SceneItem {
                locked: true,
                node: NodeId(2),
                geom: SceneGeom::Curve(Arc::new(polyline)),
            },
        ];
        let targets = targets(Snap::NearCurves, &items, Plane::world_xy());
        let actual = nearest(&project, &targets, projected + radial * 5.0).unwrap();
        assert!(actual.distance(circle_point) < 2e-3, "{actual:?}");
        assert!((actual.distance(circle_plane.origin) - 3.0).abs() < 1e-12);
        let edge = Vec3::new(4.0, 4.0, 6.0);
        let pointer = project.point(edge).unwrap() - egui::vec2(3.0, 0.0);
        assert!(nearest(&project, &targets, pointer).unwrap().distance(edge) < 1e-6);
        assert_eq!(
            nearest(
                &project,
                &targets,
                project.point(circle_plane.origin).unwrap()
            ),
            None
        );
    }

    #[test]
    fn perpendicular_snap_uses_3d_feet_on_segments_arcs_and_splines() {
        let perpendicular =
            |project: &ViewportProjection, targets: &[SnapTarget], pointer, reference| {
                constrained_curve_point(
                    project,
                    targets,
                    pointer,
                    CurveRelation::Perpendicular,
                    reference,
                )
            };
        let camera = Camera {
            view: CameraView::Top,
            ..Camera::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let project = ViewportProjection::new(&camera, rect);
        let line = SnapTarget::Segment([Vec3::new(-3.0, 0.0, 1.0), Vec3::new(3.0, 0.0, 4.0)]);
        let expected = Vec3::new(1.0, 0.0, 3.0);
        let reference = expected + Vec3::new(-1.0, 2.0, 2.0);
        let pointer = project.point(expected).unwrap() + egui::vec2(4.0, -4.0);
        assert_eq!(
            perpendicular(&project, &[line], pointer, reference),
            Some(expected)
        );
        let targets = [SnapTarget::Segment([Vec3::ZERO, Vec3::X])];
        assert!(perpendicular(
            &project,
            &targets,
            project.point(Vec3::X).unwrap(),
            Vec3::new(2.0, 1.0, 0.0)
        )
        .is_none());

        let angle: f64 = 0.67;
        let radial = Vec3::new(angle.cos(), angle.sin(), 0.0);
        let arc_plane = Plane::world_xy_at(Vec3::Z * 2.0);
        let arc = Curve::Arc {
            plane: arc_plane,
            radius: 3.0,
            start_angle: 1.2,
            end_angle: 0.3,
        };
        let foot = arc_plane.origin + radial * 3.0;
        let reference = arc_plane.origin + radial * 5.0 + Vec3::Z;
        let targets = [SnapTarget::Curve(CurveSnap::new(arc))];
        let point =
            perpendicular(&project, &targets, project.point(foot).unwrap(), reference).unwrap();
        assert!(point.distance(foot) < 1e-9);
        let outside = arc_plane.origin - radial * 3.0;
        assert!(perpendicular(
            &project,
            &targets,
            project.point(outside).unwrap(),
            reference
        )
        .is_none());

        let spline = Curve::Nurbs(
            mantis_kernel::curve::NurbsCurve::from_points(
                &[
                    Vec3::new(-3.0, 0.0, 1.0),
                    Vec3::new(-1.0, 3.0, 2.0),
                    Vec3::new(1.0, 3.0, 3.0),
                    Vec3::new(3.0, 0.0, 4.0),
                ],
                3,
                false,
            )
            .unwrap(),
        );
        let parameter = 0.41;
        let foot = spline.point_at(parameter);
        let reference = foot + spline.tangent_at(parameter).any_perpendicular() * 2.0;
        let targets = [SnapTarget::Curve(CurveSnap::new(spline))];
        let pointer = project.point(foot).unwrap() + egui::vec2(4.0, 4.0);
        let point = perpendicular(&project, &targets, pointer, reference).unwrap();
        assert!(point.distance(foot) < 1e-6, "{point:?}");
    }

    #[test]
    fn tangent_snap_uses_curve_contacts_and_rejects_non_tangent_references() {
        let camera = Camera {
            view: CameraView::Top,
            ..Camera::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let project = ViewportProjection::new(&camera, rect);
        let plane = Plane::world_xy_at(Vec3::Z * 3.0);
        let circle = Curve::Circle { plane, radius: 3.0 };
        let targets = [SnapTarget::Curve(CurveSnap::new(circle))];
        let anchor = Vec3::new(5.0, 0.0, 3.0);
        let tangent = |targets: &[SnapTarget], pointer, reference| {
            constrained_curve_point(
                &project,
                targets,
                pointer,
                CurveRelation::Tangent,
                reference,
            )
        };
        for expected in [Vec3::new(1.8, 2.4, 3.0), Vec3::new(1.8, -2.4, 3.0)] {
            let pointer = project.point(expected).unwrap() + egui::vec2(5.0, -2.0);
            assert!(
                tangent(&targets, pointer, anchor)
                    .unwrap()
                    .distance(expected)
                    < 1e-9
            );
            assert!(tangent(&targets, pointer, anchor + Vec3::Z).is_none());
            assert!(tangent(&targets, pointer, plane.origin).is_none());
        }
        let arc = Curve::Arc {
            plane,
            radius: 3.0,
            start_angle: 0.0,
            end_angle: 1.2,
        };
        let targets = [SnapTarget::Curve(CurveSnap::new(arc))];
        let pointer = project.point(Vec3::new(1.8, -2.4, 3.0)).unwrap();
        assert!(tangent(&targets, pointer, anchor).is_none());

        let spline = Curve::Nurbs(
            mantis_kernel::curve::NurbsCurve::from_points(
                &[
                    Vec3::new(-3.0, 0.0, 1.0),
                    Vec3::new(-1.0, 3.0, 2.0),
                    Vec3::new(1.0, 3.0, 3.0),
                    Vec3::new(3.0, 0.0, 4.0),
                ],
                3,
                false,
            )
            .unwrap(),
        );
        let parameter = 0.37;
        let expected = spline.point_at(parameter);
        let reference = expected + spline.tangent_at(parameter) * 2.0;
        let targets = [SnapTarget::Curve(CurveSnap::new(spline))];
        let pointer = project.point(expected).unwrap() + egui::vec2(3.0, 3.0);
        let point = tangent(&targets, pointer, reference).unwrap();
        assert!(point.distance(expected) < 1e-5, "{point:?}");
    }

    #[test]
    fn endpoint_snap_includes_closed_corners_join_vertices_and_smooth_seams() {
        let corners = [
            Vec3::new(-2.0, 0.0, 4.0),
            Vec3::new(1.0, 0.0, 4.0),
            Vec3::new(1.0, 3.0, 4.0),
            Vec3::new(-2.0, 3.0, 4.0),
        ];
        let joined = [
            Vec3::new(4.0, 0.0, 2.0),
            Vec3::new(6.0, 0.0, 2.0),
            Vec3::new(6.0, 1.0, 2.0),
            Vec3::new(8.0, 1.0, 2.0),
        ];
        let circle = Curve::Circle {
            plane: Plane::world_xy_at(Vec3::new(-4.0, -3.0, 5.0)),
            radius: 2.0,
        };
        let seam = circle.point_at(0.0);
        let curves = [
            Curve::Polyline {
                points: corners.into_iter().chain([corners[0]]).collect(),
                closed: true,
            },
            Curve::PolyCurve(
                PolyCurve::new(
                    vec![
                        Curve::Line {
                            a: joined[0],
                            b: joined[1],
                        },
                        Curve::Polyline {
                            points: joined[1..].to_vec(),
                            closed: false,
                        },
                    ],
                    false,
                )
                .unwrap(),
            ),
            circle,
        ];
        let items: Vec<_> = curves
            .into_iter()
            .enumerate()
            .map(|(index, curve)| SceneItem {
                locked: true,
                node: NodeId(index as u128),
                geom: SceneGeom::Curve(Arc::new(curve)),
            })
            .collect();
        let camera = Camera {
            view: CameraView::Top,
            ..Camera::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let project = ViewportProjection::new(&camera, rect);
        let targets = targets(Snap::Endpoints, &items, Plane::world_xy());
        assert_eq!(targets.len(), 9);
        for point in corners.into_iter().chain(joined).chain([seam]) {
            let pointer = project.point(point).unwrap() + egui::vec2(2.0, 1.0);
            assert_eq!(nearest(&project, &targets, pointer), Some(point));
        }
    }

    #[test]
    fn hovering_a_polyline_segment_snaps_to_its_midpoint() {
        let curve = Curve::Polyline {
            points: vec![Vec3::ZERO, Vec3::X * 6.0, Vec3::new(6.0, 4.0, 0.0)],
            closed: false,
        };
        let camera = Camera {
            view: CameraView::Top,
            ..Camera::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let project = ViewportProjection::new(&camera, rect);
        let pointer = project.point(Vec3::new(6.0, 0.7, 0.0)).unwrap();
        let items = [SceneItem {
            locked: true,
            node: NodeId(1),
            geom: SceneGeom::Curve(Arc::new(curve)),
        }];
        let points = targets(Snap::Midpoints, &items, Plane::world_xy());
        assert_eq!(points.len(), 2);
        assert_eq!(
            nearest(&project, &points, pointer),
            Some(Vec3::new(6.0, 2.0, 0.0))
        );
    }

    #[test]
    fn exact_ellipse_and_closed_planar_polyline_supply_centers() {
        let origin = Vec3::new(1.0, -2.0, 3.0);
        let plane = Plane::from_normal(origin, Vec3::new(0.0, 1.0, 1.0));
        let ellipse = Curve::ellipse(&plane, 5.0, 3.0);
        assert!(curve_center(&ellipse).unwrap().distance(origin) < 1e-12);
        let mut profile = vec![
            plane.point_at(0.0, 0.0),
            plane.point_at(4.0, 0.0),
            plane.point_at(3.0, 2.0),
            plane.point_at(0.0, 1.0),
            origin,
        ];
        assert!(
            polyline_center(&profile)
                .unwrap()
                .distance(plane.point_at(1.75, 0.75))
                < 1e-12
        );
        profile[3] = profile[3] + plane.normal();
        assert!(polyline_center(&profile).is_none());
    }

    #[test]
    fn quadrants_follow_rotated_construction_axes_and_respect_arc_limits() {
        let is_point = |target: &SnapTarget, expected: Vec3| matches!(target, SnapTarget::Point { point, .. } if point.distance(expected) < 1e-10);
        let circle_plane = Plane::world_xy_at(Vec3::new(0.0, 0.0, 2.0));
        let circle = Curve::Circle {
            plane: circle_plane,
            radius: 3.0,
        };
        let x = (Vec3::X + Vec3::Y).normalized();
        let y = (-Vec3::X + Vec3::Y).normalized();
        let active = Plane {
            origin: Vec3::ZERO,
            x_axis: x,
            y_axis: y,
        };
        let mut points = Vec::new();
        add_quadrants(&mut points, &circle, active);
        assert_eq!(points.len(), 4);
        for direction in [x, y, -x, -y] {
            let expected = circle_plane.origin + direction * 3.0;
            assert!(points.iter().any(|target| is_point(target, expected)));
        }

        let clockwise = Curve::Arc {
            plane: circle_plane,
            radius: 3.0,
            start_angle: FRAC_PI_2,
            end_angle: 0.0,
        };
        points.clear();
        add_quadrants(&mut points, &clockwise, active);
        assert_eq!(points.len(), 1);
        assert!(is_point(&points[0], circle_plane.origin + x * 3.0));

        let ellipse = Curve::ellipse(&circle_plane, 4.0, 2.0);
        points.clear();
        add_quadrants(&mut points, &ellipse, active);
        assert_eq!(points.len(), 8);
        let extreme = circle_plane.origin + Vec3::new(8.0, 2.0, 0.0) / 5.0_f64.sqrt();
        assert!(points.iter().any(|target| is_point(target, extreme)));
        let axis_end = circle_plane.origin + Vec3::X * 4.0;
        assert!(points.iter().any(|target| is_point(target, axis_end)));
    }

    #[test]
    fn mesh_vertex_snap_uses_real_vertices_and_prefers_the_front_one() {
        let mesh = mantis_kernel::Mesh {
            positions: vec![
                Vec3::ZERO,
                Vec3::new(0.0, 0.0, 2.0),
                Vec3::new(3.0, 2.0, 0.0),
                Vec3::new(-0.0, 0.0, 2.0),
                Vec3::new(0.0, 0.0, 6.0),
            ],
            indices: vec![[0, 1, 2], [0, 3, 2], [4, 9, 2]],
            normals: Vec::new(),
        };
        let items = [SceneItem {
            locked: true,
            node: NodeId(1),
            geom: SceneGeom::Mesh(Arc::new(mesh)),
        }];
        let vertices = targets(Snap::Vertices, &items, Plane::world_xy());
        assert_eq!(vertices.len(), 3);
        let camera = Camera {
            view: CameraView::Top,
            ..Camera::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let project = ViewportProjection::new(&camera, rect);
        let corner = Vec3::new(0.0, 0.0, 2.0);
        let pointer = project.point(corner).unwrap() + egui::vec2(3.0, 2.0);
        assert_eq!(nearest(&project, &vertices, pointer), Some(corner));
    }

    #[test]
    fn mesh_edge_snap_uses_the_exact_edge_interior_and_deduplicates_wires() {
        let mesh = mantis_kernel::Mesh {
            positions: vec![
                Vec3::new(-3.0, -1.0, 2.0),
                Vec3::new(3.0, -1.0, 2.0),
                Vec3::new(-3.0, 2.0, 2.0),
                Vec3::new(-3.0, -1.0, 2.0),
                Vec3::new(3.0, -1.0, 2.0),
            ],
            indices: vec![[0, 1, 2], [2, 4, 3], [0, 3, 1]],
            normals: Vec::new(),
        };
        let items = [SceneItem {
            locked: true,
            node: NodeId(1),
            geom: SceneGeom::Mesh(Arc::new(mesh)),
        }];
        let edges = targets(Snap::MeshEdges, &items, Plane::world_xy());
        assert_eq!(edges.len(), 3);
        let camera = Camera {
            view: CameraView::Top,
            ..Camera::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let project = ViewportProjection::new(&camera, rect);
        let expected = Vec3::new(1.2, -1.0, 2.0);
        let pixel = project.point(expected).unwrap();
        let point = nearest(&project, &edges, pixel + egui::vec2(0.0, 4.0)).unwrap();
        assert!(point.distance(expected) < 1e-6, "{point:?}");
        assert!(nearest(&project, &edges, pixel + egui::vec2(0.0, 12.0)).is_none());
    }
}
