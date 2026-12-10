use super::{clip_segment_depth, screen_segment_hit, SceneGeom, SceneItem, ViewportProjection};
use mantis_graph::{AlignedDimension, AngularDimension, LeaderAnnotation, NodeId, RadialDimension};
use mantis_kernel::Vec3;
use std::collections::BTreeSet;
use std::sync::Arc;

const TEXT_COLOR: egui::Color32 = egui::Color32::from_rgb(236, 240, 245);
const PADDING: egui::Vec2 = egui::vec2(6.0, 4.0);

fn label(
    item: &SceneItem,
    projection: &ViewportProjection,
    painter: &egui::Painter,
) -> Option<(egui::Rect, Arc<egui::Galley>)> {
    let (anchor, text) = match &item.geom {
        SceneGeom::AnnotationDot(dot) => (projection.point(dot.anchor)?, dot.text.to_string()),
        SceneGeom::AlignedDimension(dimension) => {
            let [first, second] = dimension.extension_ends();
            let midpoint = projection.point(first + (second - first) * 0.5)?;
            let offset =
                project_segment(projection, [first, second]).map_or(egui::Vec2::ZERO, |[a, b]| {
                    let normal = (b - a).rot90().normalized();
                    if normal.y > 0.0 {
                        -normal
                    } else {
                        normal
                    }
                });
            (
                midpoint + offset * 16.0,
                format!("{:.3}", dimension.length()),
            )
        }
        SceneGeom::RadialDimension(dimension) => {
            let prefix = if dimension.diameter { "Ø" } else { "R" };
            (
                projection.point(dimension.label)?,
                format!("{prefix}{:.3}", dimension.length()),
            )
        }
        SceneGeom::AngularDimension(dimension) => {
            let center = projection.point(dimension.apex)?;
            let anchor = projection.point(dimension.label())?;
            let offset = (anchor - center).normalized() * 16.0;
            (
                anchor + offset,
                format!("{:.3}°", dimension.radians().to_degrees()),
            )
        }
        SceneGeom::LeaderAnnotation(leader) => (
            projection.point(*leader.points().last()?)?,
            leader.text.to_string(),
        ),
        _ => return None,
    };
    if !projection.rect.contains(anchor) {
        return None;
    }
    let wrap_width = (projection.rect.width() - PADDING.x * 2.0).clamp(1.0, 240.0);
    let text = painter.layout(
        text,
        egui::FontId::proportional(14.0),
        TEXT_COLOR,
        wrap_width,
    );
    let size = text.size() + PADDING * 2.0;
    let center = if let SceneGeom::LeaderAnnotation(leader) = &item.geom {
        let (_, previous) = leader.points().split_last()?;
        let direction = previous
            .last()
            .and_then(|point| projection.point(*point))
            .map_or(1.0, |point| if point.x <= anchor.x { 1.0 } else { -1.0 });
        anchor + egui::vec2(direction * (size.x * 0.5 + 4.0), 0.0)
    } else {
        anchor
    };
    let bounds = egui::Rect::from_center_size(center, size);
    Some((bounds, text))
}

fn project_segment(
    projection: &ViewportProjection,
    [start, end]: [Vec3; 2],
) -> Option<[egui::Pos2; 2]> {
    let [start, end] = clip_segment_depth(start, end, projection.eye, projection.forward)?;
    Some([projection.point(start)?, projection.point(end)?])
}

pub(super) fn paint_dimension(
    dimension: AlignedDimension,
    projection: &ViewportProjection,
    painter: &egui::Painter,
    color: egui::Color32,
) {
    paint_strokes(dimension.segments(), projection, painter, color);
    let [first, second] = dimension.extension_ends();
    let (Some(a), Some(b)) = (projection.point(first), projection.point(second)) else {
        return;
    };
    paint_arrow(painter, a, b, color);
    paint_arrow(painter, b, a, color);
}

pub(super) fn paint_radial_dimension(
    dimension: RadialDimension,
    projection: &ViewportProjection,
    painter: &egui::Painter,
    color: egui::Color32,
) {
    let segments = dimension.segments();
    paint_strokes(segments, projection, painter, color);
    let [[start, rim], [_, label]] = segments;
    if let (Some(a), Some(b)) = (projection.point(start), projection.point(rim)) {
        let label = projection
            .point(label)
            .filter(|label| label.distance(b) >= 10.0);
        paint_arrow(painter, b, label.unwrap_or(a), color);
        if dimension.diameter {
            paint_arrow(painter, a, b, color);
        }
    }
}

pub(super) fn paint_angular_dimension(
    dimension: AngularDimension,
    projection: &ViewportProjection,
    painter: &egui::Painter,
    color: egui::Color32,
) {
    paint_strokes(dimension.segments(), projection, painter, color);
    let arc = dimension.arc();
    for [tip, direction] in [[0.0, 0.12], [1.0, 0.88]] {
        let (Some(tip), Some(direction)) = (
            projection.point(arc.point_at(tip)),
            projection.point(arc.point_at(direction)),
        ) else {
            continue;
        };
        paint_arrow(painter, tip, direction, color);
    }
}

fn paint_leader(
    leader: &LeaderAnnotation,
    projection: &ViewportProjection,
    painter: &egui::Painter,
    color: egui::Color32,
) {
    let points = leader.points();
    paint_strokes(leader.segments(), projection, painter, color);
    if let (Some(tip), Some(next)) = (projection.point(points[0]), projection.point(points[1])) {
        paint_arrow(painter, tip, next, color);
    }
}

fn paint_strokes(
    segments: impl IntoIterator<Item = [Vec3; 2]>,
    projection: &ViewportProjection,
    painter: &egui::Painter,
    color: egui::Color32,
) {
    let stroke = egui::Stroke::new(1.25, color);
    for line in segments {
        if let Some(screen) = project_segment(projection, line) {
            painter.line_segment(screen, stroke);
        }
    }
}

fn paint_arrow(painter: &egui::Painter, tip: egui::Pos2, other: egui::Pos2, color: egui::Color32) {
    let distance = tip.distance(other);
    if distance < 10.0 {
        return;
    }
    let direction = (other - tip) / distance;
    let size = (distance * 0.24).min(8.0);
    let base = tip + direction * size;
    let wing = direction.rot90() * (size * 0.38);
    painter.add(egui::Shape::convex_polygon(
        vec![tip, base + wing, base - wing],
        color,
        egui::Stroke::NONE,
    ));
}

pub(super) fn pick(
    items: &[SceneItem],
    projection: &ViewportProjection,
    painter: &egui::Painter,
    pointer: egui::Pos2,
) -> Option<NodeId> {
    if !projection.rect.contains(pointer) {
        return None;
    }
    items
        .iter()
        .rev()
        .filter(|item| !item.locked)
        .find_map(|item| {
            if label(item, projection, painter).is_some_and(|(bounds, _)| bounds.contains(pointer))
            {
                return Some(item.node);
            }
            let hit =
                |[a, b]: [Vec3; 2]| screen_segment_hit(projection, pointer, a, b, 5.0).is_some();
            let picked = match item.geom {
                SceneGeom::AlignedDimension(dimension) => dimension.segments().into_iter().any(hit),
                SceneGeom::RadialDimension(dimension) => dimension.segments().into_iter().any(hit),
                SceneGeom::AngularDimension(dimension) => dimension.segments().any(hit),
                SceneGeom::LeaderAnnotation(ref leader) => leader.segments().any(hit),
                _ => false,
            };
            picked.then_some(item.node)
        })
}

pub(super) fn paint(
    items: &[SceneItem],
    projection: &ViewportProjection,
    painter: &egui::Painter,
    selection: &BTreeSet<NodeId>,
) {
    for item in items {
        let border = if !item.locked && selection.contains(&item.node) {
            egui::Color32::from_rgb(232, 150, 60)
        } else if matches!(
            item.geom,
            SceneGeom::AlignedDimension(_)
                | SceneGeom::RadialDimension(_)
                | SceneGeom::AngularDimension(_)
        ) {
            egui::Color32::from_rgb(174, 205, 255)
        } else {
            egui::Color32::from_rgb(110, 124, 141)
        };
        match item.geom {
            SceneGeom::AlignedDimension(dimension) => {
                paint_dimension(dimension, projection, painter, border)
            }
            SceneGeom::RadialDimension(dimension) => {
                paint_radial_dimension(dimension, projection, painter, border)
            }
            SceneGeom::AngularDimension(dimension) => {
                paint_angular_dimension(dimension, projection, painter, border)
            }
            SceneGeom::LeaderAnnotation(ref leader) => {
                paint_leader(leader, projection, painter, border)
            }
            _ => {}
        }
        let Some((bounds, text)) = label(item, projection, painter) else {
            continue;
        };
        painter.rect_filled(bounds, 5.0, egui::Color32::from_rgb(33, 41, 52));
        painter.rect_stroke(
            bounds,
            5.0,
            egui::Stroke::new(1.0, border),
            egui::StrokeKind::Inside,
        );
        painter.galley(bounds.min + PADDING, text, TEXT_COLOR);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::{Camera, CameraView};
    use mantis_graph::AnnotationDot;
    use mantis_kernel::Vec3;

    #[test]
    fn dot_pick_uses_the_visible_label_at_different_zoom_levels() {
        let mut item = SceneItem {
            node: NodeId(1),
            geom: SceneGeom::AnnotationDot(
                AnnotationDot::new(Vec3::ZERO, "Review the edge").unwrap(),
            ),
            locked: false,
        };
        let mut camera = Camera {
            view: CameraView::Top,
            ..Camera::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let context = egui::Context::default();
        let _ = context.run(egui::RawInput::default(), |context| {
            let painter = context.layer_painter(egui::LayerId::background());
            let initial = ViewportProjection::new(&camera, rect);
            let (bounds, _) = label(&item, &initial, &painter).unwrap();
            assert_eq!(bounds.center(), rect.center());
            let edge = egui::pos2(bounds.right() - 1.0, bounds.center().y);
            assert!(edge.distance(bounds.center()) > 7.0);
            assert_eq!(
                pick(std::slice::from_ref(&item), &initial, &painter, edge),
                Some(item.node)
            );
            camera.dolly(300.0);
            let zoomed = ViewportProjection::new(&camera, rect);
            assert_eq!(
                label(&item, &zoomed, &painter).unwrap().0.size(),
                bounds.size()
            );
            item.locked = true;
            assert_eq!(
                pick(std::slice::from_ref(&item), &zoomed, &painter, edge),
                None
            );
        });
    }

    #[test]
    fn aligned_dimension_picks_extension_and_dimension_lines() {
        let dimension = AlignedDimension::new(Vec3::ZERO, Vec3::X * 4.0, Vec3::Y * 2.0).unwrap();
        let item = SceneItem {
            node: NodeId(2),
            geom: SceneGeom::AlignedDimension(dimension),
            locked: false,
        };
        let camera = Camera {
            view: CameraView::Top,
            ..Camera::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let projection = ViewportProjection::new(&camera, rect);
        let context = egui::Context::default();
        let _ = context.run(egui::RawInput::default(), |context| {
            let painter = context.layer_painter(egui::LayerId::background());
            for point in [Vec3::Y, Vec3::new(2.0, 2.0, 0.0)] {
                let screen = projection.point(point).unwrap();
                assert_eq!(
                    pick(std::slice::from_ref(&item), &projection, &painter, screen),
                    Some(item.node)
                );
            }
            let screen = projection.point(Vec3::new(2.0, 1.0, 0.0)).unwrap();
            assert_eq!(
                pick(std::slice::from_ref(&item), &projection, &painter, screen),
                None
            );
        });
    }
}
