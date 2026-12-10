use super::{SceneGeom, SceneItem, ViewportProjection};
use mantis_graph::NodeId;
use mantis_kernel::{BBox, Curve, Vec3};
use std::{collections::BTreeSet, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum MarkerKind {
    Start,
    End,
    Seam,
    Joint,
}

impl MarkerKind {
    const ALL: [Self; 4] = [Self::Start, Self::End, Self::Seam, Self::Joint];

    fn color(self) -> egui::Color32 {
        let [r, g, b] = match self {
            Self::Start => [109, 221, 128],
            Self::End => [252, 124, 108],
            Self::Seam => [246, 208, 100],
            Self::Joint => [112, 193, 249],
        };
        egui::Color32::from_rgb(r, g, b)
    }
}

pub(super) struct CurveEnds {
    nodes: BTreeSet<NodeId>,
    kinds: BTreeSet<MarkerKind>,
    curves: Vec<Arc<Curve>>,
    markers: Vec<(MarkerKind, Vec3)>,
    focused: Option<usize>,
}

impl CurveEnds {
    pub fn new(
        nodes: &BTreeSet<NodeId>,
        args: &[&str],
        scene: &[SceneItem],
    ) -> Result<Self, String> {
        let kinds = if args.is_empty() || matches!(args, [arg] if arg.eq_ignore_ascii_case("all")) {
            BTreeSet::from(MarkerKind::ALL)
        } else {
            args.iter()
                .map(|arg| match arg.to_ascii_lowercase().as_str() {
                    "start" | "starts" => Ok(MarkerKind::Start),
                    "end" | "ends" => Ok(MarkerKind::End),
                    "seam" | "seams" => Ok(MarkerKind::Seam),
                    "joint" | "joints" => Ok(MarkerKind::Joint),
                    _ => Err("Use All, Starts, Ends, Seams, or Joints."),
                })
                .collect::<Result<BTreeSet<_>, _>>()?
        };
        let mut ends = Self {
            nodes: nodes.clone(),
            kinds,
            curves: Vec::new(),
            markers: Vec::new(),
            focused: None,
        };
        ends.refresh(scene);
        if ends.curves.is_empty() {
            return Err("Select at least one visible curve to show its ends.".into());
        }
        Ok(ends)
    }

    pub fn refresh(&mut self, scene: &[SceneItem]) {
        let curves: Vec<_> = scene
            .iter()
            .filter_map(|item| match &item.geom {
                SceneGeom::Curve(curve) if self.nodes.contains(&item.node) => {
                    Some(Arc::clone(curve))
                }
                _ => None,
            })
            .collect();
        if curves.len() == self.curves.len()
            && curves
                .iter()
                .zip(&self.curves)
                .all(|(a, b)| Arc::ptr_eq(a, b))
        {
            return;
        }
        self.curves = curves;
        self.focused = None;
        self.markers.clear();
        for curve in &self.curves {
            let closed = curve.is_closed();
            let start_kind = if closed {
                MarkerKind::Seam
            } else {
                MarkerKind::Start
            };
            if self.kinds.contains(&start_kind) {
                self.markers.push((start_kind, curve.point_at(0.0)));
            }
            if !closed && self.kinds.contains(&MarkerKind::End) {
                self.markers.push((MarkerKind::End, curve.point_at(1.0)));
            }
            if let Curve::PolyCurve(polycurve) = curve.as_ref() {
                if self.kinds.contains(&MarkerKind::Joint) {
                    self.markers.extend(
                        polycurve
                            .segments()
                            .iter()
                            .skip(1)
                            .map(|segment| (MarkerKind::Joint, segment.point_at(0.0))),
                    );
                }
            }
        }
        self.markers.retain(|(_, point)| point.is_finite());
    }

    pub fn count(&self) -> usize {
        self.markers.len()
    }

    pub fn zoom(&mut self, args: &[&str]) -> Result<(BBox, String), String> {
        let count = self.count();
        if count == 0 {
            return Err("Show endpoint markers on visible curves before zooming.".into());
        }
        let mode = args
            .first()
            .map_or_else(|| "current".into(), |arg| arg.to_ascii_lowercase());
        let focused = match (mode.as_str(), args.len()) {
            ("all", 1) => None,
            ("current", 0 | 1) => Some(self.focused.unwrap_or(0)),
            ("next", 1) => Some(self.focused.map_or(0, |index| (index + 1) % count)),
            ("previous", 1) => Some(
                self.focused
                    .map_or(count - 1, |index| (index + count - 1) % count),
            ),
            _ => return Err("Use ShowEnds Zoom with All, Current, Next, or Previous.".into()),
        };
        self.focused = focused;
        if let Some(index) = focused {
            let point = self.markers[index].1;
            Ok((
                BBox::from_points(&[point]),
                format!("Framed marker {} of {count}.", index + 1),
            ))
        } else {
            let mut bounds = BBox::EMPTY;
            for &(_, point) in &self.markers {
                bounds.include(point);
            }
            Ok((bounds, format!("Framed {count} curve endpoint markers.")))
        }
    }

    pub fn paint(&self, painter: &egui::Painter, projection: &ViewportProjection) {
        for (index, &(kind, point)) in self.markers.iter().enumerate() {
            let Some(screen) = projection.point(point) else {
                continue;
            };
            let radius = if self.focused == Some(index) {
                6.0
            } else {
                4.0
            };
            let color = kind.color();
            let outline = egui::Stroke::new(1.0, egui::Color32::BLACK);
            match kind {
                MarkerKind::Start => {
                    painter.rect(
                        egui::Rect::from_center_size(screen, egui::Vec2::splat(2.0 * radius)),
                        0.0,
                        color,
                        outline,
                        egui::StrokeKind::Inside,
                    );
                }
                MarkerKind::End => {
                    painter.circle(screen, radius, color, outline);
                }
                MarkerKind::Seam => {
                    let corners = [[radius, 0.0], [0.0, radius], [-radius, 0.0], [0.0, -radius]]
                        .map(|[x, y]| screen + egui::vec2(x, y));
                    painter.add(egui::Shape::convex_polygon(
                        corners.to_vec(),
                        color,
                        outline,
                    ));
                }
                MarkerKind::Joint => {
                    let stroke = egui::Stroke::new(2.0, color);
                    for dy in [-radius, radius] {
                        let diagonal = egui::vec2(radius, dy);
                        painter.line_segment([screen - diagonal, screen + diagonal], stroke);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mantis_kernel::{polycurve::PolyCurve, Plane};

    #[test]
    fn reports_open_ends_closed_seams_and_joints_and_frames_visible_markers() {
        let a = Vec3::ZERO;
        let b = Vec3::new(2.0, 0.0, 0.0);
        let c = Vec3::new(2.0, 3.0, 0.0);
        let create = |node, curve| SceneItem {
            node: NodeId(node),
            geom: SceneGeom::Curve(Arc::new(curve)),
            locked: false,
        };
        let poly = PolyCurve::new(
            vec![Curve::Line { a, b }, Curve::Line { a: b, b: c }],
            false,
        )
        .unwrap();
        let circle = Curve::Circle {
            plane: Plane::world_xy(),
            radius: 4.0,
        };
        let seam = circle.point_at(0.0);
        let scene = [create(1, Curve::PolyCurve(poly)), create(2, circle)];
        let selection = BTreeSet::from([NodeId(1), NodeId(2)]);
        let mut overlay = CurveEnds::new(&selection, &[], &scene).unwrap();
        assert_eq!(
            overlay.markers,
            [
                (MarkerKind::Start, a),
                (MarkerKind::End, c),
                (MarkerKind::Joint, b),
                (MarkerKind::Seam, seam)
            ]
        );
        assert_eq!(overlay.zoom(&["Previous"]).unwrap().0.center(), seam);
        assert_eq!(overlay.zoom(&["Next"]).unwrap().0.center(), a);
        let (bounds, _) = overlay.zoom(&["All"]).unwrap();
        assert_eq!(bounds, BBox::from_points(&[a, b, c, seam]));
        overlay.refresh(&scene[1..]);
        assert_eq!(overlay.markers, [(MarkerKind::Seam, seam)]);
        let filtered = CurveEnds::new(&selection, &["Joints", "Seams"], &scene).unwrap();
        assert_eq!(
            filtered.markers,
            [(MarkerKind::Joint, b), (MarkerKind::Seam, seam)]
        );
    }
}
