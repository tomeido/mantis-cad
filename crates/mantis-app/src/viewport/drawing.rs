use super::{Camera, CameraView, SceneGeom, SceneItem, ViewportProjection};
use mantis_kernel::Vec3;

const SNAP_DISTANCE: f32 = 9.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Tool {
    #[default]
    Select,
    Point,
    Line,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Snap {
    #[default]
    Off,
    Grid,
    Endpoints,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Draw {
    Point(Vec3),
    Line(Vec3, Vec3),
}

impl Draw {
    pub fn command(self) -> String {
        match self {
            Self::Point(p) => format!("Point {} {} {}", p.x, p.y, p.z),
            Self::Line(a, b) => format!("Line {} {} {} {} {} {}", a.x, a.y, a.z, b.x, b.y, b.z),
        }
    }
}

#[derive(Default)]
pub(super) struct Drawing {
    pub tool: Tool,
    snap: Snap,
    start: Option<Vec3>,
}

impl Drawing {
    pub fn toolbar(&mut self, ui: &mut egui::Ui) {
        let previous = self.tool;
        let selected = match self.tool {
            Tool::Select => "Select",
            Tool::Point => "Point",
            Tool::Line => "Line",
        };
        egui::ComboBox::from_id_salt("viewport_tool")
            .selected_text(selected)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.tool, Tool::Select, "Select");
                ui.selectable_value(&mut self.tool, Tool::Point, "Point");
                ui.selectable_value(&mut self.tool, Tool::Line, "Line");
            })
            .response
            .on_hover_text("Viewport tool");
        if self.tool != previous {
            self.start = None;
        }
        if self.tool != Tool::Select {
            let selected = match self.snap {
                Snap::Off => "Snap off",
                Snap::Grid => "Snap to grid",
                Snap::Endpoints => "Snap to endpoints",
            };
            egui::ComboBox::from_id_salt("viewport_snap")
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.snap, Snap::Off, "Off");
                    ui.selectable_value(&mut self.snap, Snap::Grid, "Grid");
                    ui.selectable_value(
                        &mut self.snap,
                        Snap::Endpoints,
                        "Points and curve endpoints",
                    );
                });
        }
    }

    pub fn hint(&self) -> &'static str {
        match (self.tool, self.start) {
            (Tool::Point, _) => "Click a point · Esc cancel",
            (Tool::Line, None) => "Click the line start · Esc cancel",
            (Tool::Line, Some(_)) => "Click the line end · Esc cancel",
            (Tool::Select, _) => "",
        }
    }

    pub fn cancel(&mut self) {
        self.tool = Tool::Select;
        self.start = None;
    }

    pub fn place(&mut self, point: Vec3) -> Result<Option<Draw>, &'static str> {
        let action = match (self.tool, self.start) {
            (Tool::Point, _) => Draw::Point(point),
            (Tool::Line, None) => {
                self.start = Some(point);
                return Ok(None);
            }
            (Tool::Line, Some(start)) => {
                if point.distance(start) < 1e-9 {
                    return Err("Choose a different line endpoint.");
                }
                Draw::Line(start, point)
            }
            (Tool::Select, _) => return Ok(None),
        };
        self.cancel();
        Ok(Some(action))
    }

    pub fn candidate(
        &self,
        camera: &Camera,
        project: &ViewportProjection,
        items: &[SceneItem],
        pointer: egui::Pos2,
    ) -> Option<(Vec3, bool)> {
        let endpoint = if self.snap == Snap::Endpoints {
            nearest_endpoint(project, items, pointer)
        } else {
            None
        };
        if let Some(point) = endpoint {
            return Some((point, true));
        }
        let point = point_on_grid(camera, project, pointer)?;
        if self.snap == Snap::Grid {
            Some((
                Vec3::new(point.x.round(), point.y.round(), point.z.round()),
                true,
            ))
        } else {
            Some((point, false))
        }
    }

    pub fn preview(
        &self,
        painter: &egui::Painter,
        project: &ViewportProjection,
        candidate: (Vec3, bool),
    ) {
        let (point, snapped) = candidate;
        let Some(screen) = project.point(point) else {
            return;
        };
        let color = if snapped {
            egui::Color32::from_rgb(107, 220, 171)
        } else {
            egui::Color32::from_rgb(226, 231, 239)
        };
        let stroke = egui::Stroke::new(1.4, color);
        if let Some(start) = self.start.and_then(|start| project.point(start)) {
            painter.line_segment([start, screen], stroke);
            painter.circle_filled(start, 2.5, color);
        }
        if snapped {
            painter.rect_stroke(
                egui::Rect::from_center_size(screen, egui::Vec2::splat(9.0)),
                egui::CornerRadius::ZERO,
                stroke,
                egui::StrokeKind::Middle,
            );
        } else {
            painter.line_segment(
                [screen - egui::vec2(5.0, 0.0), screen + egui::vec2(5.0, 0.0)],
                stroke,
            );
            painter.line_segment(
                [screen - egui::vec2(0.0, 5.0), screen + egui::vec2(0.0, 5.0)],
                stroke,
            );
        }
    }
}

fn point_on_grid(
    camera: &Camera,
    project: &ViewportProjection,
    pointer: egui::Pos2,
) -> Option<Vec3> {
    let (origin, direction) = project.ray(pointer);
    let normal = match camera.view {
        CameraView::Front | CameraView::Back => Vec3::Y,
        CameraView::Right | CameraView::Left => Vec3::X,
        _ => Vec3::Z,
    };
    let divisor = direction.dot(normal);
    if divisor.abs() < 1e-9 {
        return None;
    }
    let distance = -origin.dot(normal) / divisor;
    let hit = origin + direction * distance;
    let point = hit - normal * hit.dot(normal);
    project.point(point)?;
    (distance > 0.0).then_some(point)
}

fn nearest_endpoint(
    project: &ViewportProjection,
    items: &[SceneItem],
    pointer: egui::Pos2,
) -> Option<Vec3> {
    let mut best: Option<(f32, f64, Vec3)> = None;
    let mut consider = |point: Vec3| {
        if let Some(screen) = project.point(point) {
            let distance = screen.distance(pointer);
            let depth = project.depth(point);
            if distance <= SNAP_DISTANCE
                && best.is_none_or(|(previous, previous_depth, _)| {
                    distance < previous - 0.1
                        || ((distance - previous).abs() <= 0.1 && depth < previous_depth)
                })
            {
                best = Some((distance, depth, point));
            }
        }
    };
    for item in items {
        match &item.geom {
            SceneGeom::Point(point) => consider(*point),
            SceneGeom::Curve(curve) if !curve.is_closed() => {
                consider(curve.point_at(0.0));
                consider(curve.point_at(1.0));
            }
            _ => {}
        }
    }
    best.map(|(_, _, point)| point)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mantis_graph::NodeId;

    #[test]
    fn viewport_line_waits_for_two_distinct_points_and_resets() {
        let mut drawing = Drawing {
            tool: Tool::Line,
            ..Drawing::default()
        };
        assert_eq!(drawing.place(Vec3::X).unwrap(), None);
        assert!(drawing.place(Vec3::X).is_err());
        assert_eq!(
            drawing.place(Vec3::Y).unwrap(),
            Some(Draw::Line(Vec3::X, Vec3::Y))
        );
        assert_eq!(drawing.tool, Tool::Select);
        assert_eq!(drawing.start, None);
    }

    #[test]
    fn viewport_grid_and_endpoint_snaps_return_world_points() {
        let camera = Camera {
            view: CameraView::Front,
            ..Camera::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let project = ViewportProjection::new(&camera, rect);
        let point = Vec3::new(1.2, -2.0, 2.8);
        let pointer = project.point(point).unwrap();
        let items = [SceneItem {
            node: NodeId(1),
            geom: SceneGeom::Point(point),
        }];
        let mut drawing = Drawing {
            tool: Tool::Point,
            snap: Snap::Endpoints,
            start: None,
        };
        assert_eq!(
            drawing.candidate(&camera, &project, &items, pointer),
            Some((point, true))
        );
        drawing.snap = Snap::Grid;
        assert_eq!(
            drawing.candidate(&camera, &project, &items, pointer),
            Some((Vec3::new(1.0, 0.0, 3.0), true))
        );
        drawing.snap = Snap::Off;
        let (free, snapped) = drawing
            .candidate(&camera, &project, &items, pointer)
            .unwrap();
        assert!(!snapped);
        assert!(free.distance(Vec3::new(point.x, 0.0, point.z)) < 1e-6);
    }
}
