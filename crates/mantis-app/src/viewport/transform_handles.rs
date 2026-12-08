use super::{drawing::Draw, SceneItem, ViewportProjection, FOVY};
use egui::{Align2, Color32, FontId, Pos2, Rect, Stroke, StrokeKind};
use mantis_graph::NodeId;
use mantis_kernel::{BBox, Plane, Vec3};
use std::collections::BTreeSet;
use std::f64::consts::{PI, TAU};

const HANDLE_LENGTH: f32 = 42.0;
const HANDLE_RADIUS: f32 = 9.0;
const CENTER_SIZE: f32 = 12.0;
const RING_RADIUS: f32 = 62.0;
const RING_SEGMENTS: u32 = 48;
const SCALE_HANDLE_DISTANCE: f32 = 84.0;
const SCALE_HANDLE_SIZE: f32 = 11.0;

#[derive(Clone, Copy)]
struct Handle {
    axis: usize,
    direction: Vec3,
    tip: Pos2,
    scale_tip: Option<Pos2>,
}

#[derive(Clone, Copy)]
enum MoveConstraint {
    Axis(Handle),
    Plane(Plane),
}

impl MoveConstraint {
    fn offset(self, project: &ViewportProjection, pointer: Pos2, pivot: Vec3) -> Option<Vec3> {
        match self {
            Self::Axis(handle) => axis_coordinate(project, pointer, pivot, handle.direction)
                .map(|value| handle.direction * value),
            Self::Plane(plane) => plane_offset(project, pointer, pivot, plane),
        }
    }

    fn label(self, displacement: Vec3) -> String {
        match self {
            Self::Axis(handle) => format!("{:+.3}", displacement.dot(handle.direction)),
            Self::Plane(plane) => format!(
                "X {:+.3}   Y {:+.3}",
                displacement.dot(plane.x_axis),
                displacement.dot(plane.y_axis),
            ),
        }
    }
}

#[derive(Clone, Copy)]
enum Constraint {
    Move(MoveConstraint),
    Rotation(Plane),
    Scale(Handle),
}

fn plane_offset(
    project: &ViewportProjection,
    pointer: Pos2,
    pivot: Vec3,
    plane: Plane,
) -> Option<Vec3> {
    let (origin, ray) = project.ray(pointer);
    let normal = plane.normal();
    let incidence = ray.dot(normal);
    if incidence.abs() < 0.035 {
        return None;
    }
    let relative = origin - pivot;
    let point = relative - ray * (relative.dot(normal) / incidence);
    let offset = plane.x_axis * point.dot(plane.x_axis) + plane.y_axis * point.dot(plane.y_axis);
    offset.is_finite().then_some(offset)
}

struct RotationRing {
    plane: Plane,
    path: Vec<Pos2>,
}

impl RotationRing {
    fn at(
        project: &ViewportProjection,
        pivot: Vec3,
        center: Pos2,
        plane: Plane,
        radius: f64,
    ) -> Option<Self> {
        if project.ray(center).1.dot(plane.normal()).abs() < 0.26 {
            return None;
        }
        let path = (0..=RING_SEGMENTS)
            .map(|step| {
                let angle = f64::from(step) * TAU / f64::from(RING_SEGMENTS);
                let (sin, cos) = angle.sin_cos();
                let offset = plane.x_axis * cos + plane.y_axis * sin;
                project.point(pivot + offset * radius)
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self { plane, path })
    }

    fn hit(&self, pointer: Pos2) -> bool {
        self.path.windows(2).any(|segment| {
            let line = segment[1] - segment[0];
            let along = ((pointer - segment[0]).dot(line) / line.length_sq().max(f32::EPSILON))
                .clamp(0.0, 1.0);
            pointer.distance(segment[0] + line * along) <= 6.0
        })
    }
}

pub(super) struct Handles {
    pivot: Vec3,
    center: Pos2,
    axes: Vec<Handle>,
    plane: Option<Plane>,
    ring: Option<RotationRing>,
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
                if vector.length() < 5.0 {
                    return None;
                }
                let screen_direction = vector.normalized();
                let move_tip = center + screen_direction * HANDLE_LENGTH;
                let scale_tip = center + screen_direction * SCALE_HANDLE_DISTANCE;
                let scale_tip = axis_coordinate(project, scale_tip, pivot, direction)
                    .filter(|distance| *distance > mantis_kernel::math::EPS)
                    .map(|_| scale_tip);
                Some(Handle {
                    axis,
                    direction,
                    tip: move_tip,
                    scale_tip,
                })
            })
            .collect();
        Some(Self {
            pivot,
            center,
            axes,
            plane: (project.ray(center).1.dot(plane.normal()).abs() >= 0.035).then_some(plane),
            ring: RotationRing::at(
                project,
                pivot,
                center,
                plane,
                probe * f64::from(RING_RADIUS / HANDLE_LENGTH),
            ),
        })
    }

    fn hit(&self, pointer: Pos2) -> Option<Constraint> {
        if let Some(plane) = self
            .plane
            .filter(|_| self.center.distance(pointer) <= CENTER_SIZE)
        {
            return Some(Constraint::Move(MoveConstraint::Plane(plane)));
        }
        self.axes
            .iter()
            .map(|handle| (handle.tip.distance(pointer), *handle))
            .filter(|(distance, _)| *distance <= HANDLE_RADIUS + 3.0)
            .min_by(|(left, _), (right, _)| left.total_cmp(right))
            .map(|(_, handle)| Constraint::Move(MoveConstraint::Axis(handle)))
            .or_else(|| {
                self.axes
                    .iter()
                    .filter_map(|handle| Some((handle.scale_tip?.distance(pointer), *handle)))
                    .filter(|(distance, _)| *distance <= SCALE_HANDLE_SIZE * 0.75)
                    .min_by(|(left, _), (right, _)| left.total_cmp(right))
                    .map(|(_, handle)| Constraint::Scale(handle))
            })
            .or_else(|| {
                self.ring
                    .as_ref()
                    .filter(|ring| ring.hit(pointer))
                    .map(|ring| Constraint::Rotation(ring.plane))
            })
    }

    fn paint(&self, painter: &egui::Painter, active: Option<Constraint>) {
        let colors = [
            Color32::from_rgb(246, 128, 119),
            Color32::from_rgb(134, 215, 143),
            Color32::from_rgb(135, 176, 252),
        ];
        let background = Color32::from_rgb(28, 31, 36);
        let foreground = Color32::from_rgb(235, 240, 248);
        if let Some(ring) = &self.ring {
            let stroke = if matches!(active, Some(Constraint::Rotation(_))) {
                Stroke::new(2.6, colors[2])
            } else {
                Stroke::new(1.5, Color32::from_rgb(105, 130, 171))
            };
            painter.add(egui::Shape::line(ring.path.clone(), stroke));
        }
        for handle in &self.axes {
            let color = colors[handle.axis];
            let emphasized = matches!(active, Some(Constraint::Move(MoveConstraint::Axis(hit))) if hit.axis == handle.axis);
            painter.line_segment([self.center, handle.tip], Stroke::new(1.6, color));
            if let Some(scale_tip) = handle.scale_tip {
                let length = egui::Vec2::splat(SCALE_HANDLE_SIZE);
                let rect = Rect::from_center_size(scale_tip, length);
                let scale_active =
                    matches!(active, Some(Constraint::Scale(hit)) if hit.axis == handle.axis);
                painter.line_segment(
                    [handle.tip, scale_tip],
                    Stroke::new(1.0, color.gamma_multiply(0.65)),
                );
                painter.rect_filled(rect, 2.0, if scale_active { color } else { background });
                painter.rect_stroke(rect, 2.0, Stroke::new(1.5, color), StrokeKind::Inside);
            }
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
        if self.plane.is_some() {
            let rect = Rect::from_center_size(self.center, egui::Vec2::splat(CENTER_SIZE));
            let color = if matches!(active, Some(Constraint::Move(MoveConstraint::Plane(_)))) {
                foreground
            } else {
                background
            };
            painter.rect_filled(rect, 2.0, color);
            painter.rect_stroke(rect, 2.0, Stroke::new(1.6, foreground), StrokeKind::Inside);
        } else {
            painter.circle_filled(self.center, 2.6, foreground);
        }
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

fn rotation_angle(
    project: &ViewportProjection,
    pointer: Pos2,
    pivot: Vec3,
    plane: Plane,
) -> Option<f64> {
    if project.point(pivot)?.distance(pointer) < 8.0 {
        return None;
    }
    let sample = plane_offset(project, pointer, pivot, plane)?;
    Some(sample.dot(plane.y_axis).atan2(sample.dot(plane.x_axis)))
}

fn signed_turn(radians: f64) -> f64 {
    (radians + PI).rem_euclid(TAU) - PI
}

enum Motion {
    Move {
        constraint: MoveConstraint,
        start: Vec3,
        displacement: Vec3,
    },
    Rotate {
        plane: Plane,
        previous: f64,
        radians: f64,
    },
    Scale {
        handle: Handle,
        start: f64,
        factor: f64,
    },
}

impl Motion {
    fn begin(
        constraint: Constraint,
        project: &ViewportProjection,
        pointer: Pos2,
        pivot: Vec3,
    ) -> Option<Self> {
        match constraint {
            Constraint::Rotation(plane) => Some(Self::Rotate {
                plane,
                previous: rotation_angle(project, pointer, pivot, plane)?,
                radians: 0.0,
            }),
            Constraint::Move(constraint) => Some(Self::Move {
                constraint,
                start: constraint.offset(project, pointer, pivot)?,
                displacement: Vec3::ZERO,
            }),
            Constraint::Scale(handle) => {
                let start = axis_coordinate(project, pointer, pivot, handle.direction)?;
                (start > mantis_kernel::math::EPS).then_some(Self::Scale {
                    handle,
                    start,
                    factor: 1.0,
                })
            }
        }
    }

    fn update(&mut self, project: &ViewportProjection, pointer: Pos2, pivot: Vec3) {
        match self {
            Self::Move {
                constraint,
                start,
                displacement,
            } => {
                if let Some(value) = constraint.offset(project, pointer, pivot) {
                    *displacement = value - *start;
                }
            }
            Self::Rotate {
                plane,
                previous,
                radians,
            } => {
                if let Some(value) = rotation_angle(project, pointer, pivot, *plane) {
                    *radians += signed_turn(value - *previous);
                    *previous = value;
                }
            }
            Self::Scale {
                handle,
                start,
                factor,
            } => {
                if let Some(value) = axis_coordinate(project, pointer, pivot, handle.direction)
                    .map(|coordinate| coordinate / *start)
                    .filter(|value| value.abs() <= 1e9)
                {
                    *factor = value;
                }
            }
        }
    }

    fn finish(self, sources: BTreeSet<NodeId>, pivot: Vec3) -> Option<Draw> {
        let epsilon = mantis_kernel::math::EPS;
        match self {
            Self::Move { displacement, .. }
                if displacement.is_finite() && displacement.length_sq() > epsilon.powi(2) =>
            {
                Some(Draw::Translation {
                    sources,
                    displacement,
                    copy: false,
                })
            }
            Self::Rotate { plane, radians, .. }
                if radians.is_finite() && signed_turn(radians).abs() > epsilon =>
            {
                Some(Draw::Rotation {
                    sources,
                    center: pivot,
                    normal: plane.normal(),
                    radians,
                    copy: false,
                })
            }
            Self::Scale { handle, factor, .. } if (factor - 1.0).abs() > epsilon => {
                Some(Draw::ScaleAlongAxis {
                    sources,
                    center: pivot,
                    axis: handle.axis,
                    factor,
                })
            }
            _ => None,
        }
    }

    fn constraint(&self) -> Constraint {
        match *self {
            Self::Move { constraint, .. } => Constraint::Move(constraint),
            Self::Rotate { plane, .. } => Constraint::Rotation(plane),
            Self::Scale { handle, .. } => Constraint::Scale(handle),
        }
    }

    fn preview_pivot(&self, pivot: Vec3) -> Vec3 {
        match *self {
            Self::Move { displacement, .. } => pivot + displacement,
            Self::Rotate { .. } | Self::Scale { .. } => pivot,
        }
    }

    fn label(&self) -> String {
        match *self {
            Self::Move {
                constraint,
                displacement,
                ..
            } => constraint.label(displacement),
            Self::Rotate { radians, .. } => format!("{:+.1}°", radians.to_degrees()),
            Self::Scale { handle, factor, .. } => {
                format!("{} ×{factor:.3}", ["X", "Y", "Z"][handle.axis])
            }
        }
    }
}

struct Drag {
    sources: BTreeSet<NodeId>,
    pivot: Vec3,
    motion: Motion,
    cancelled: bool,
}

#[derive(Default)]
pub(super) struct TransformHandles {
    drag: Option<Drag>,
}

impl TransformHandles {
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
            if let Some(motion) = pointer.and_then(|pointer| {
                let handles = Handles::at(project, bbox.center(), plane)?;
                let constraint = handles.hit(pointer)?;
                Motion::begin(constraint, project, pointer, handles.pivot)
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
                        pivot: bbox.center(),
                        motion,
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
            if let Some(pointer) = pointer {
                drag.motion.update(project, pointer, drag.pivot);
            }
        }
        if !down {
            let drag = self.drag.take().unwrap();
            if released && !drag.cancelled {
                return (true, drag.motion.finish(drag.sources, drag.pivot));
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
            |drag| drag.motion.preview_pivot(drag.pivot),
        );
        let Some(handles) = Handles::at(project, pivot, plane) else {
            return;
        };
        let active = drag
            .map(|drag| drag.motion.constraint())
            .or_else(|| pointer.and_then(|pointer| handles.hit(pointer)));
        handles.paint(painter, active);
        if let Some(drag) = drag {
            painter.text(
                handles.center + egui::vec2(10.0, 12.0),
                Align2::LEFT_TOP,
                drag.motion.label(),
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

    #[test]
    fn dragging_the_center_stays_in_the_plane_through_the_selection() {
        let rect = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(500.0, 360.0));
        let project = ViewportProjection::new(&Camera::default(), rect);
        let pivot = Vec3::new(1.0, 3.0, 2.0);
        let plane = Plane {
            origin: Vec3::ZERO,
            x_axis: Vec3::Y,
            y_axis: Vec3::Z,
        };
        let delta = Vec3::new(0.0, 1.5, -0.8);
        let pointer = project.point(pivot + delta).unwrap();
        let moved = MoveConstraint::Plane(plane)
            .offset(&project, pointer, pivot)
            .unwrap();
        assert!(moved.distance(delta) < 1e-5);
    }

    #[test]
    fn rotation_ring_tracks_a_custom_plane_across_the_angle_seam() {
        let rect = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(500.0, 360.0));
        let camera = Camera {
            view: CameraView::Right,
            ..Default::default()
        };
        let project = ViewportProjection::new(&camera, rect);
        let pivot = Vec3::new(2.0, 3.0, 1.0);
        let plane = Plane {
            origin: Vec3::ZERO,
            x_axis: Vec3::Y,
            y_axis: Vec3::Z,
        };
        let handles = Handles::at(&project, pivot, plane).unwrap();
        let ring = handles.ring.as_ref().unwrap();
        assert!(matches!(
            handles.hit(ring.path[6]),
            Some(Constraint::Rotation(_))
        ));
        assert!(matches!(
            handles.hit(handles.center),
            Some(Constraint::Move(MoveConstraint::Plane(_)))
        ));

        let pointer = |degrees: f64| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            project
                .point(pivot + (plane.x_axis * cos + plane.y_axis * sin) * 3.0)
                .unwrap()
        };
        let mut motion =
            Motion::begin(Constraint::Rotation(plane), &project, pointer(175.0), pivot).unwrap();
        motion.update(&project, pointer(-175.0), pivot);
        motion.update(&project, pointer(-125.0), pivot);
        let selected = BTreeSet::from([NodeId(1), NodeId(2)]);
        let Some(Draw::Rotation {
            sources,
            center,
            normal,
            radians,
            copy: false,
        }) = motion.finish(selected.clone(), pivot)
        else {
            panic!("expected a rotation");
        };
        assert_eq!(sources, selected);
        assert_eq!(center, pivot);
        assert_eq!(normal, Vec3::X);
        assert!((radians.to_degrees() - 60.0).abs() < 1e-4);

        let edge_on = Plane {
            origin: Vec3::ZERO,
            x_axis: Vec3::X,
            y_axis: Vec3::Y,
        };
        assert!(Handles::at(&project, pivot, edge_on)
            .unwrap()
            .ring
            .is_none());
    }

    #[test]
    fn square_handles_scale_along_the_local_axis_from_the_selection_pivot() {
        let rect = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(500.0, 360.0));
        let camera = Camera {
            view: CameraView::Right,
            ..Default::default()
        };
        let project = ViewportProjection::new(&camera, rect);
        let pivot = Vec3::new(0.0, 2.0, 4.0);
        let plane = Plane {
            origin: Vec3::ZERO,
            x_axis: Vec3::Y,
            y_axis: Vec3::Z,
        };
        let handles = Handles::at(&project, pivot, plane).unwrap();
        let axis = handles.axes.iter().find(|handle| handle.axis == 0).unwrap();
        let start = axis.scale_tip.unwrap();
        let constraint = handles.hit(start).unwrap();
        assert!(matches!(constraint, Constraint::Scale(_)));
        let mut motion = Motion::begin(constraint, &project, start, pivot).unwrap();
        motion.update(&project, start + (start - handles.center), pivot);
        let selected = BTreeSet::from([NodeId(1)]);
        let action = motion.finish(selected.clone(), pivot).unwrap();
        let Draw::ScaleAlongAxis {
            sources,
            center,
            axis,
            factor,
        } = action
        else {
            panic!("expected a directional scale");
        };
        assert_eq!(sources, selected);
        assert_eq!(center, pivot);
        assert_eq!(axis, 0);
        assert!((factor - 2.0).abs() < 1e-6);
    }
}
