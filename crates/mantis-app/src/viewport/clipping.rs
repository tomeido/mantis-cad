use super::{layers, object_locks, screen_segment_hit, ObjectVisibility, ViewportProjection};
use mantis_graph::{EvalOutput, Graph, Node, NodeId, ParamValue};
use mantis_kernel::{Plane, Vec3};
use std::collections::BTreeSet;

pub(crate) const WIDTH: &str = "__clipping_width";
pub(crate) const HEIGHT: &str = "__clipping_height";
pub(crate) const ENABLED: &str = "__clipping_enabled";
pub(crate) const FLIPPED: &str = "__clipping_flipped";
pub(crate) const MAX_ACTIVE: usize = 32;

pub(crate) fn is_clipping_plane(node: &Node) -> bool {
    node.type_name == "clipping_plane"
}

pub(crate) fn enabled(node: &Node) -> bool {
    node.params
        .get(ENABLED)
        .and_then(ParamValue::as_bool)
        .unwrap_or(true)
}

#[derive(Clone, Copy)]
struct Widget {
    node: NodeId,
    enabled: bool,
    locked: bool,
    frame: Plane,
    normal: Vec3,
    width: f64,
    height: f64,
}

impl Widget {
    fn segments(self) -> [[Vec3; 2]; 5] {
        let [a, b, c, d] = [
            self.frame.origin,
            self.frame.point_at(self.width, 0.0),
            self.frame.point_at(self.width, self.height),
            self.frame.point_at(0.0, self.height),
        ];
        let center = a.lerp(c, 0.5);
        let direction = center + self.normal * (self.width.min(self.height) * 0.28);
        [[a, b], [b, c], [c, d], [d, a], [center, direction]]
    }
}

#[derive(Default)]
pub(super) struct Clipping {
    widgets: Vec<Widget>,
    pub(super) planes: Vec<(Vec3, Vec3)>,
}

impl Clipping {
    pub(super) fn collect(graph: &Graph, eval: &EvalOutput, visible: &ObjectVisibility) -> Self {
        let mut clipping = Self::default();
        for (&id, node) in &graph.nodes {
            if !is_clipping_plane(node) || !node.preview() || !visible.shows(id) {
                continue;
            }
            if layers::membership(graph, node).is_some_and(|layer| !layers::visible(graph, layer)) {
                continue;
            }
            let Some(frame) = eval
                .outputs
                .get(&id)
                .and_then(|ports| ports.first())
                .and_then(|value| value.as_plane())
            else {
                continue;
            };
            let size = |key| {
                let size = node
                    .params
                    .get(key)
                    .and_then(ParamValue::as_number)
                    .unwrap_or(10.0);
                (size.is_finite() && size > 0.0).then_some(size)
            };
            let (Some(width), Some(height)) = (size(WIDTH), size(HEIGHT)) else {
                continue;
            };
            let flipped = node.params.get(FLIPPED).and_then(ParamValue::as_bool) == Some(true);
            let normal = if flipped {
                -frame.normal()
            } else {
                frame.normal()
            };
            let enabled = enabled(node) && clipping.planes.len() < MAX_ACTIVE;
            if enabled {
                clipping.planes.push((frame.origin, normal));
            }
            clipping.widgets.push(Widget {
                node: id,
                enabled,
                locked: object_locks::is_locked(node),
                frame,
                normal,
                width,
                height,
            });
        }
        clipping
    }

    pub(super) fn is_empty(&self) -> bool {
        self.widgets.is_empty()
    }

    pub(super) fn allows(&self, point: Vec3) -> bool {
        includes_point(&self.planes, point)
    }

    pub(super) fn uniforms(&self) -> Vec<f32> {
        self.planes
            .iter()
            .flat_map(|(origin, normal)| {
                [normal.x, normal.y, normal.z, -origin.dot(*normal)].map(|value| value as f32)
            })
            .collect()
    }

    pub(super) fn pick(&self, project: &ViewportProjection, pointer: egui::Pos2) -> Option<NodeId> {
        self.widgets
            .iter()
            .filter(|widget| !widget.locked)
            .filter_map(|widget| {
                widget
                    .segments()
                    .into_iter()
                    .filter_map(|[a, b]| screen_segment_hit(project, pointer, a, b, 6.0))
                    .map(|point| project.depth(point))
                    .min_by(f64::total_cmp)
                    .map(|depth| (depth, widget.node))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, node)| node)
    }

    pub(super) fn paint(
        &self,
        painter: &egui::Painter,
        project: &ViewportProjection,
        selection: &BTreeSet<NodeId>,
    ) {
        for widget in &self.widgets {
            let color = if selection.contains(&widget.node) {
                egui::Color32::from_rgb(232, 150, 60)
            } else if widget.enabled {
                egui::Color32::from_rgb(102, 212, 220)
            } else {
                egui::Color32::from_rgb(137, 149, 162)
            };
            for [a, b] in widget.segments() {
                let Some([a, b]) = super::clip_segment_depth(a, b, project.eye, project.forward)
                else {
                    continue;
                };
                if let (Some(a), Some(b)) = (project.point(a), project.point(b)) {
                    painter.line_segment([a, b], egui::Stroke::new(1.5, color));
                }
            }
        }
    }
}

pub(super) fn includes_point(planes: &[(Vec3, Vec3)], point: Vec3) -> bool {
    planes
        .iter()
        .all(|(origin, normal)| (point - *origin).dot(*normal) >= 0.0)
}

pub(super) fn clip_segment(
    planes: &[(Vec3, Vec3)],
    mut start: Vec3,
    mut end: Vec3,
) -> Option<[Vec3; 2]> {
    for (origin, normal) in planes {
        let a = (start - *origin).dot(*normal);
        let b = (end - *origin).dot(*normal);
        if a < 0.0 && b < 0.0 {
            return None;
        }
        if (a < 0.0) != (b < 0.0) {
            let crossing = start.lerp(end, a / (a - b));
            if a < 0.0 {
                start = crossing;
            } else {
                end = crossing;
            }
        }
    }
    Some([start, end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipping_intersects_independent_half_spaces() {
        let planes = [(Vec3::ZERO, Vec3::X), (Vec3::X, -Vec3::X)];
        let a = Vec3::new(-1.0, 0.0, 0.0);
        let b = Vec3::new(2.0, 0.0, 0.0);
        assert_eq!(clip_segment(&planes, a, b), Some([Vec3::ZERO, Vec3::X]));
        assert_eq!(clip_segment(&planes, b, a), Some([Vec3::X, Vec3::ZERO]));
        assert_eq!(clip_segment(&planes, a, a + Vec3::Y), None);
        assert!(includes_point(&planes, Vec3::X));
        assert!(!includes_point(&planes, b));
    }
}
