use super::{drawing::Draw, SceneItem, ViewportProjection, FOVY};
use egui::{Align2, Color32, FontId, Pos2, Stroke};
use mantis_graph::NodeId;
use mantis_kernel::{BBox, Plane, Vec3};
use std::collections::BTreeSet;

const HANDLE_LENGTH: f32 = 42.0;
const HANDLE_RADIUS: f32 = 9.0;

#[derive(Clone, Copy)]
struct Handle {
    axis: usize,
    direction: Vec3,
    tip: Pos2,
}

pub(super) struct Handles {
    pivot: Vec3,
    center: Pos2,
    axes: Vec<Handle>,
}

impl Handles {
    fn at(project: &ViewportProjection, pivot: Vec3, plane: Plane) -> Option<Self> {
        let center = project.point(pivot)?;
        let half_height = if project.perspective {
            project.depth(pivot) * (FOVY * 0.5).tan()
        } else {
            project.half_height
        };
        let probe = half_height * f64::from(2.0 * HANDLE_LENGTH / project.rect.height());
        let axes = [plane.x_axis, plane.y_axis, plane.normal()]
            .into_iter()
            .enumerate()
            .filter_map(|(axis, direction)| {
                let vector = project.point(pivot + direction * probe)? - center;
                (vector.length() >= 5.0).then(|| Handle {
                    axis,
                    direction,
                    tip: center + vector.normalized() * HANDLE_LENGTH,
                })
            })
            .collect();
        Some(Self {
            pivot,
            center,
            axes,
        })
    }

    fn hit(&self, pointer: Pos2) -> Option<Handle> {
        self.axes
            .iter()
            .map(|handle| (handle.tip.distance(pointer), *handle))
            .filter(|(distance, _)| *distance <= HANDLE_RADIUS + 3.0)
            .min_by(|(left, _), (right, _)| left.total_cmp(right))
            .map(|(_, handle)| handle)
    }

    fn paint(&self, painter: &egui::Painter, active: Option<usize>) {
        let colors = [
            Color32::from_rgb(246, 128, 119),
            Color32::from_rgb(134, 215, 143),
            Color32::from_rgb(135, 176, 252),
        ];
        let background = Color32::from_rgb(28, 31, 36);
        for handle in &self.axes {
            let color = colors[handle.axis];
            let emphasized = active == Some(handle.axis);
            painter.line_segment([self.center, handle.tip], Stroke::new(1.6, color));
            painter.circle(
                handle.tip,
                HANDLE_RADIUS,
                if emphasized { color } else { background },
                Stroke::new(1.6, color),
            );
            painter.text(
                handle.tip,
                Align2::CENTER_CENTER,
                ["X", "Y", "Z"][handle.axis],
                FontId::proportional(12.0),
                if emphasized { background } else { color },
            );
        }
        painter.circle_filled(self.center, 2.6, Color32::from_rgb(235, 240, 248));
    }
}

fn axis_coordinate(
    project: &ViewportProjection,
    pointer: Pos2,
    pivot: Vec3,
    axis: Vec3,
) -> Option<f64> {
    let (origin, ray) = project.ray(pointer);
    let alignment = ray.dot(axis);
    let perpendicular = 1.0 - alignment * alignment;
    if perpendicular < 1e-4 {
        return None;
    }
    let offset = origin - pivot;
    let value = (offset.dot(axis) - alignment * offset.dot(ray)) / perpendicular;
    value.is_finite().then_some(value)
}

struct Drag {
    sources: BTreeSet<NodeId>,
    handle: Handle,
    pivot: Vec3,
    start: f64,
    distance: f64,
    cancelled: bool,
}

#[derive(Default)]
pub(super) struct MoveHandles {
    drag: Option<Drag>,
}

impl MoveHandles {
    pub(super) fn cancel(&mut self) {
        if let Some(drag) = &mut self.drag {
            drag.cancelled = true;
        }
    }

    pub(super) fn interact(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        project: &ViewportProjection,
        frame: Option<(BBox, Plane)>,
        scene: &[SceneItem],
        selection: &BTreeSet<NodeId>,
    ) -> (bool, Option<Draw>) {
        let (pointer, pressed, released, down) = ui.input(|i| {
            let button = egui::PointerButton::Primary;
            (
                i.pointer.latest_pos(),
                i.pointer.button_pressed(button),
                i.pointer.button_released(button),
                i.pointer.button_down(button),
            )
        });
        if let Some((bbox, plane)) = frame.filter(|_| response.contains_pointer()) {
            if let Some((handle, start)) = pointer.and_then(|pointer| {
                let handles = Handles::at(project, bbox.center(), plane)?;
                let handle = handles.hit(pointer)?;
                let start = axis_coordinate(project, pointer, handles.pivot, handle.direction)?;
                Some((handle, start))
            }) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                if pressed && self.drag.is_none() {
                    let sources = scene
                        .iter()
                        .map(|item| item.node)
                        .filter(|id| selection.contains(id))
                        .collect();
                    self.drag = Some(Drag {
                        sources,
                        handle,
                        pivot: bbox.center(),
                        start,
                        distance: 0.0,
                        cancelled: false,
                    });
                }
            }
        }
        let Some(drag) = &mut self.drag else {
            return (false, None);
        };
        if frame.is_none()
            || !drag.sources.is_subset(selection)
            || ui.input(|i| i.key_pressed(egui::Key::Escape))
        {
            drag.cancelled = true;
        }
        if !drag.cancelled {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            if let Some(value) = pointer.and_then(|pointer| {
                axis_coordinate(project, pointer, drag.pivot, drag.handle.direction)
            }) {
                drag.distance = value - drag.start;
            }
        }
        if !down {
            let drag = self.drag.take().unwrap();
            if released
                && !drag.cancelled
                && drag.distance.is_finite()
                && drag.distance.abs() > mantis_kernel::math::EPS
            {
                return (
                    true,
                    Some(Draw::Translation {
                        sources: drag.sources,
                        displacement: drag.handle.direction * drag.distance,
                        copy: false,
                    }),
                );
            }
        }
        (true, None)
    }

    pub(super) fn paint(
        &self,
        painter: &egui::Painter,
        project: &ViewportProjection,
        bbox: BBox,
        plane: Plane,
        pointer: Option<Pos2>,
    ) {
        let drag = self.drag.as_ref().filter(|drag| !drag.cancelled);
        let pivot = drag.map_or_else(
            || bbox.center(),
            |drag| drag.pivot + drag.handle.direction * drag.distance,
        );
        let Some(handles) = Handles::at(project, pivot, plane) else {
            return;
        };
        let active = drag.map(|drag| drag.handle.axis).or_else(|| {
            pointer
                .and_then(|pointer| handles.hit(pointer))
                .map(|handle| handle.axis)
        });
        handles.paint(painter, active);
        if let Some(drag) = drag {
            painter.text(
                handles.center + egui::vec2(10.0, 12.0),
                Align2::LEFT_TOP,
                format!("{:+.3}", drag.distance),
                FontId::proportional(13.0),
                Color32::from_rgb(235, 240, 248),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::{Camera, CameraView};

    #[test]
    fn dragging_axis_recovers_the_world_distance_in_perspective_and_top_view() {
        let rect = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(500.0, 360.0));
        for view in [CameraView::Perspective, CameraView::Top] {
            let camera = Camera {
                view,
                ..Default::default()
            };
            let project = ViewportProjection::new(&camera, rect);
            let pivot = Vec3::new(1.0, 0.0, 0.0);
            let pointer = project.point(pivot + Vec3::X * 2.75).unwrap();
            assert!(
                (axis_coordinate(&project, pointer, pivot, Vec3::X).unwrap() - 2.75).abs() < 1e-5
            );
        }
    }
}
