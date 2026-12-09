use super::{SceneGeom, SceneItem, ViewportProjection};
use mantis_graph::NodeId;
use std::collections::BTreeSet;
use std::sync::Arc;

const TEXT_COLOR: egui::Color32 = egui::Color32::from_rgb(236, 240, 245);
const PADDING: egui::Vec2 = egui::vec2(6.0, 4.0);

fn label(
    item: &SceneItem,
    projection: &ViewportProjection,
    painter: &egui::Painter,
) -> Option<(egui::Rect, Arc<egui::Galley>)> {
    let SceneGeom::AnnotationDot(dot) = &item.geom else {
        return None;
    };
    let anchor = projection.point(dot.anchor)?;
    if !projection.rect.contains(anchor) {
        return None;
    }
    let wrap_width = (projection.rect.width() - PADDING.x * 2.0).clamp(1.0, 240.0);
    let text = painter.layout(
        dot.text.to_string(),
        egui::FontId::proportional(14.0),
        TEXT_COLOR,
        wrap_width,
    );
    let bounds = egui::Rect::from_center_size(anchor, text.size() + PADDING * 2.0);
    Some((bounds, text))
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
            let (bounds, _) = label(item, projection, painter)?;
            bounds.contains(pointer).then_some(item.node)
        })
}

pub(super) fn paint(
    items: &[SceneItem],
    projection: &ViewportProjection,
    painter: &egui::Painter,
    selection: &BTreeSet<NodeId>,
) {
    for item in items {
        let Some((bounds, text)) = label(item, projection, painter) else {
            continue;
        };
        let border = if !item.locked && selection.contains(&item.node) {
            egui::Color32::from_rgb(232, 150, 60)
        } else {
            egui::Color32::from_rgb(110, 124, 141)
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
}
