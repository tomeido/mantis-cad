use super::{
    clip_segment_depth, screen_segment_fraction, SceneGeom, SceneItem, ViewportProjection,
};
use mantis_kernel::{Curve, Vec3};

pub(super) const SNAP_DISTANCE: f32 = 9.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Snap {
    #[default]
    Off,
    Grid,
    Endpoints,
    Midpoints,
    Centers,
}

pub(super) struct SnapTarget {
    point: Vec3,
    guide: Vec<Vec3>,
}

impl SnapTarget {
    fn point(point: Vec3) -> Self {
        Self {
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
        Self { point, guide }
    }
}

pub(super) fn targets(mode: Snap, items: &[SceneItem]) -> Vec<SnapTarget> {
    let mut targets = Vec::new();
    if matches!(mode, Snap::Off | Snap::Grid) {
        return targets;
    }
    for item in items {
        match (mode, &item.geom) {
            (Snap::Endpoints, SceneGeom::Point(point)) => targets.push(SnapTarget::point(*point)),
            (Snap::Endpoints, SceneGeom::Curve(curve)) if !curve.is_closed() => {
                targets.extend([0.0, 1.0].map(|t| SnapTarget::point(curve.point_at(t))));
            }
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
            _ => {}
        }
    }
    targets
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

pub(super) fn nearest(
    project: &ViewportProjection,
    targets: &[SnapTarget],
    pointer: egui::Pos2,
) -> Option<Vec3> {
    let mut best: Option<(bool, f32, f64, Vec3)> = None;
    for target in targets {
        let Some(screen) = project.point(target.point) else {
            continue;
        };
        let point_distance = screen.distance(pointer);
        let by_guide = point_distance > SNAP_DISTANCE;
        let distance = if by_guide {
            target
                .guide
                .windows(2)
                .filter_map(|pair| {
                    let [a, b] =
                        clip_segment_depth(pair[0], pair[1], project.eye, project.forward)?;
                    let start = project.point(a)?;
                    let edge = project.point(b)? - start;
                    let t = screen_segment_fraction(pointer, start, edge);
                    Some((start + edge * t).distance(pointer))
                })
                .fold(f32::INFINITY, f32::min)
        } else {
            point_distance
        };
        let depth = project.depth(target.point);
        if distance <= SNAP_DISTANCE
            && best.is_none_or(|(guide, previous, previous_depth, _)| {
                (guide && !by_guide)
                    || (guide == by_guide
                        && (distance < previous - 0.1
                            || ((distance - previous).abs() <= 0.1 && depth < previous_depth)))
            })
        {
            best = Some((by_guide, distance, depth, target.point));
        }
    }
    best.map(|(_, _, _, point)| point)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::{Camera, CameraView};
    use mantis_graph::NodeId;
    use mantis_kernel::Plane;
    use std::sync::Arc;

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
        let points = targets(Snap::Midpoints, &items);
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
}
