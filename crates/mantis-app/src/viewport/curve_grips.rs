use super::{SceneGeom, SceneItem, ViewportProjection};
use crate::viewport::drawing::Draw;
use mantis_graph::NodeId;
use mantis_kernel::{Curve, Vec3};
use std::collections::BTreeSet;
use std::sync::Arc;

#[derive(Default)]
pub(super) struct CurveGrips {
    pub enabled: bool,
    controls: Option<Controls>,
    drag: Option<GripDrag>,
}

struct Controls {
    node: NodeId,
    curve: Arc<Curve>,
    vertices: Vec<Vec3>,
    closed: bool,
}

struct GripDrag {
    index: usize,
    original: Vec3,
    normal: Vec3,
    start: Vec3,
    destination: Vec3,
}

impl CurveGrips {
    pub fn start(
        &mut self,
        scene: &[SceneItem],
        selection: &BTreeSet<NodeId>,
    ) -> Result<usize, String> {
        self.enabled = true;
        if let Err(error) = self.refresh_selection(scene, selection) {
            self.cancel();
            return Err(error);
        }
        Ok(self
            .controls
            .as_ref()
            .map_or(0, |controls| controls.vertices.len()))
    }

    pub fn refresh(&mut self, scene: &[SceneItem], selection: &BTreeSet<NodeId>) {
        if self.enabled && self.refresh_selection(scene, selection).is_err() {
            self.controls = None;
            self.drag = None;
        }
    }

    pub fn cancel(&mut self) {
        *self = Self::default();
    }

    pub fn hint(&self, editable: bool) -> &'static str {
        if self.controls.is_none() {
            "Select one unlocked curve · Esc hides control points"
        } else if editable {
            "Drag a control point in the current view · Esc hides control points"
        } else {
            "Curve control points · Esc hides control points"
        }
    }

    fn refresh_selection(
        &mut self,
        scene: &[SceneItem],
        selection: &BTreeSet<NodeId>,
    ) -> Result<(), String> {
        let mut items = scene.iter().filter(|item| selection.contains(&item.node));
        let Some(item) = items.next().filter(|item| !item.locked) else {
            return Err("Select one visible, unlocked curve.".into());
        };
        if selection.len() != 1 || items.next().is_some() {
            return Err("Select one curve to edit its control points.".into());
        }
        let SceneGeom::Curve(curve) = &item.geom else {
            return Err("Select a curve to display its control points.".into());
        };
        if self.controls.as_ref().is_some_and(|controls| {
            controls.node == item.node && Arc::ptr_eq(curve, &controls.curve)
        }) {
            return Ok(());
        }
        self.controls = Some(Controls {
            node: item.node,
            curve: Arc::clone(curve),
            vertices: curve.editable_control_vertices()?,
            closed: curve.is_closed(),
        });
        self.drag = None;
        Ok(())
    }

    pub fn interact(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        project: &ViewportProjection,
        editable: bool,
    ) -> (bool, Option<Draw>) {
        let Some(controls) = self.controls.as_ref().filter(|_| editable) else {
            self.drag = None;
            return (false, None);
        };
        let primary = egui::PointerButton::Primary;
        let pointer = response.interact_pointer_pos();
        if self.drag.is_none() && response.drag_started_by(primary) {
            if let Some(press) = ui.input(|input| input.pointer.press_origin()) {
                if let Some(index) = controls.pick(project, press) {
                    let original = controls.vertices[index];
                    let normal = project.forward;
                    if let Some(start) = point_on_plane(project, press, original, normal) {
                        self.drag = Some(GripDrag {
                            index,
                            original,
                            normal,
                            start,
                            destination: original,
                        });
                    }
                }
            }
        }
        if let Some(drag) = &mut self.drag {
            if let Some(position) = pointer
                .and_then(|pointer| point_on_plane(project, pointer, drag.original, drag.normal))
            {
                drag.destination = drag.original + (position - drag.start);
            }
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            if response.drag_stopped_by(primary) {
                let action = (drag.destination != drag.original).then(|| Draw::MoveControlPoint {
                    sources: BTreeSet::from([controls.node]),
                    index: drag.index,
                    position: drag.destination,
                });
                self.drag = None;
                return (true, action);
            }
            if !ui.input(|input| input.pointer.button_down(primary)) {
                self.drag = None;
            }
            return (true, None);
        }
        let on_grip = response
            .hover_pos()
            .and_then(|pos| controls.pick(project, pos))
            .is_some();
        if on_grip {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        (on_grip && response.clicked_by(primary), None)
    }

    pub fn paint(&self, painter: &egui::Painter, project: &ViewportProjection) {
        let Some(controls) = &self.controls else {
            return;
        };
        let marker = egui::Color32::from_rgb(91, 179, 238);
        let active = egui::Color32::from_rgb(244, 196, 86);
        let pixels = controls
            .vertices
            .iter()
            .enumerate()
            .map(|(index, &point)| {
                let drag = self.drag.as_ref().filter(|drag| drag.index == index);
                let point = drag.map_or(point, |drag| drag.destination);
                (
                    project.point(point),
                    if drag.is_some() { active } else { marker },
                )
            })
            .collect::<Vec<_>>();
        let edges = pixels
            .iter()
            .zip(pixels.iter().cycle().skip(1))
            .take(pixels.len() - usize::from(!controls.closed));
        for ((a, _), (b, _)) in edges {
            if let (Some(a), Some(b)) = (a, b) {
                painter.line_segment([*a, *b], egui::Stroke::new(1.0, marker.gamma_multiply(0.7)));
            }
        }
        for (position, color) in pixels {
            if let Some(position) = position.filter(|position| project.rect.contains(*position)) {
                let rect = egui::Rect::from_center_size(position, egui::vec2(8.0, 8.0));
                painter.rect_filled(rect, 1.0, color);
                painter.rect_stroke(
                    rect,
                    1.0,
                    egui::Stroke::new(1.0, egui::Color32::BLACK),
                    egui::StrokeKind::Inside,
                );
            }
        }
    }
}

impl Controls {
    fn pick(&self, project: &ViewportProjection, pointer: egui::Pos2) -> Option<usize> {
        if !project.rect.contains(pointer) {
            return None;
        }
        self.vertices
            .iter()
            .enumerate()
            .filter_map(|(index, &point)| {
                let distance = project.point(point)?.distance_sq(pointer);
                (distance <= 64.0).then_some((index, distance, project.depth(point)))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1).then(a.2.total_cmp(&b.2)))
            .map(|(index, _, _)| index)
    }
}

fn point_on_plane(
    project: &ViewportProjection,
    pointer: egui::Pos2,
    point: Vec3,
    normal: Vec3,
) -> Option<Vec3> {
    let (origin, direction) = project.ray(pointer);
    let cosine = direction.dot(normal);
    if cosine.abs() <= 1e-10 {
        return None;
    }
    let result = origin + direction * ((point - origin).dot(normal) / cosine);
    result.is_finite().then_some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::{Camera, CameraView};

    #[test]
    fn dragging_a_control_point_preserves_depth_in_top_view() {
        let camera = Camera {
            view: CameraView::Top,
            ..Camera::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(480.0, 320.0));
        let project = ViewportProjection::new(&camera, rect);
        let control = Vec3::new(1.0, 2.0, 3.0);
        let start = project.point(control).unwrap();
        let moved = point_on_plane(
            &project,
            start + egui::vec2(28.0, -18.0),
            control,
            project.forward,
        )
        .unwrap();
        assert!(moved.x > control.x && moved.y > control.y);
        assert!((moved.z - control.z).abs() < 1e-10);
    }
}
