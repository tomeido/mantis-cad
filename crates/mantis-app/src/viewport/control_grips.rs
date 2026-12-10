use super::{SceneGeom, SceneItem, ViewportProjection};
use crate::commands::cage_corner_sources;
use crate::state::Document;
use crate::viewport::drawing::Draw;
use mantis_graph::{NodeId, Value};
use mantis_kernel::{Curve, Vec3};
use std::collections::BTreeSet;
use std::sync::Arc;

#[derive(Default)]
pub(super) struct ControlGrips {
    mode: Option<ControlMode>,
    controls: Option<Controls>,
    drag: Option<GripDrag>,
}

#[derive(Clone, Copy)]
pub(super) enum ControlMode {
    Curve,
    Cage,
}

enum ControlTarget {
    Curve(Arc<Curve>),
    Cage,
}

struct Controls {
    node: NodeId,
    target: ControlTarget,
    vertices: Vec<Vec3>,
}

struct GripDrag {
    index: usize,
    original: Vec3,
    normal: Vec3,
    start: Vec3,
    destination: Vec3,
}

impl ControlGrips {
    pub fn enabled(&self) -> bool {
        self.mode.is_some()
    }

    pub fn start(
        &mut self,
        mode: ControlMode,
        doc: &Document,
        scene: &[SceneItem],
        selection: &BTreeSet<NodeId>,
    ) -> Result<usize, String> {
        self.mode = Some(mode);
        if let Err(error) = self.refresh_selection(mode, doc, scene, selection) {
            self.cancel();
            return Err(error);
        }
        Ok(self
            .controls
            .as_ref()
            .map_or(0, |controls| controls.vertices.len()))
    }

    pub fn refresh(&mut self, doc: &Document, scene: &[SceneItem], selection: &BTreeSet<NodeId>) {
        if self
            .mode
            .is_some_and(|mode| self.refresh_selection(mode, doc, scene, selection).is_err())
        {
            self.controls = None;
            self.drag = None;
        }
    }

    pub fn cancel(&mut self) {
        *self = Self::default();
    }

    pub fn hint(&self, editable: bool) -> &'static str {
        match (&self.controls, self.mode, editable) {
            (None, Some(ControlMode::Cage), _) => {
                "Select one unlocked cage result · Esc hides control points"
            }
            (None, _, _) => "Select one unlocked curve · Esc hides control points",
            (Some(_), _, true) => {
                "Drag a control point in the current view · Esc hides control points"
            }
            (Some(_), Some(ControlMode::Cage), false) => {
                "Cage control points · Esc hides control points"
            }
            (Some(_), _, false) => "Curve control points · Esc hides control points",
        }
    }

    fn refresh_selection(
        &mut self,
        mode: ControlMode,
        doc: &Document,
        scene: &[SceneItem],
        selection: &BTreeSet<NodeId>,
    ) -> Result<(), String> {
        let message = match mode {
            ControlMode::Curve => "Select one visible, unlocked curve.",
            ControlMode::Cage => "Select one visible, unlocked CageEdit result.",
        };
        let mut items = scene.iter().filter(|item| selection.contains(&item.node));
        let Some(item) = items.next().filter(|item| !item.locked) else {
            return Err(message.into());
        };
        if selection.len() != 1 {
            return Err(message.into());
        }
        let (target, vertices) = match mode {
            ControlMode::Curve => {
                let SceneGeom::Curve(curve) = &item.geom else {
                    return Err(message.into());
                };
                if items.next().is_some() {
                    return Err(message.into());
                }
                if self.controls.as_ref().is_some_and(|controls| {
                    controls.node == item.node && matches!(&controls.target, ControlTarget::Curve(current) if Arc::ptr_eq(curve, current))
                }) {
                    return Ok(());
                }
                (
                    ControlTarget::Curve(Arc::clone(curve)),
                    curve.editable_control_vertices()?,
                )
            }
            ControlMode::Cage => {
                let sources = cage_corner_sources(doc.display_graph(), item.node).ok_or(message)?;
                let vertices = sources
                    .into_iter()
                    .map(|(source, port)| {
                        let point = doc.last_eval.outputs.get(&source)?.get(usize::from(port))?;
                        match point {
                            Value::Vector(point) if point.is_finite() => Some(*point),
                            _ => None,
                        }
                    })
                    .collect::<Option<Vec<_>>>()
                    .ok_or("The cage needs eight evaluated control points.")?;
                if self.controls.as_ref().is_some_and(|controls| {
                    controls.node == item.node
                        && matches!(controls.target, ControlTarget::Cage)
                        && controls.vertices == vertices
                }) {
                    return Ok(());
                }
                (ControlTarget::Cage, vertices)
            }
        };
        self.controls = Some(Controls {
            node: item.node,
            target,
            vertices,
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
                let action = (drag.destination != drag.original).then(|| {
                    let sources = BTreeSet::from([controls.node]);
                    match &controls.target {
                        ControlTarget::Curve(_) => Draw::MoveControlPoint {
                            sources,
                            index: drag.index,
                            position: drag.destination,
                        },
                        ControlTarget::Cage => Draw::MoveCagePoint {
                            sources,
                            index: drag.index,
                            position: drag.destination,
                        },
                    }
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
        let draw_edge = |(left, right): (usize, usize)| {
            let (a, _) = pixels[left];
            let (b, _) = pixels[right];
            if let (Some(a), Some(b)) = (a, b) {
                painter.line_segment([a, b], egui::Stroke::new(1.0, marker.gamma_multiply(0.7)));
            }
        };
        match &controls.target {
            ControlTarget::Curve(curve) => {
                let count = pixels.len();
                (0..count - usize::from(!curve.is_closed()))
                    .map(|i| (i, (i + 1) % count))
                    .for_each(draw_edge);
            }
            ControlTarget::Cage => {
                for axis in [1, 2, 4] {
                    (0..8)
                        .filter(|index| index & axis == 0)
                        .map(|index| (index, index | axis))
                        .for_each(&draw_edge);
                }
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
