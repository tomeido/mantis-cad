use super::{SceneGeom, SceneItem, ViewportProjection};
use mantis_graph::NodeId;
use mantis_kernel::{curve_quality::MAX_COMB_SAMPLES, Curve, Vec3};
use std::{collections::BTreeSet, sync::Arc};

const MAX_SAMPLES: usize = 16_384;

pub(super) struct CurvatureGraph {
    nodes: BTreeSet<NodeId>,
    density: usize,
    scale: f64,
    curves: Vec<Arc<Curve>>,
    strokes: Result<Vec<[Vec3; 2]>, String>,
}

impl CurvatureGraph {
    pub fn new(
        nodes: &BTreeSet<NodeId>,
        args: &[&str],
        scene: &[SceneItem],
    ) -> Result<Self, String> {
        if args.len() > 2 {
            return Err("Use CurvatureGraph with an optional sample count and scale.".into());
        }
        let density = args
            .first()
            .unwrap_or(&"32")
            .parse::<usize>()
            .ok()
            .filter(|value| (2..=MAX_COMB_SAMPLES).contains(value))
            .ok_or_else(|| format!("Use an integer sample count from 2 to {MAX_COMB_SAMPLES}."))?;
        let scale = args
            .get(1)
            .unwrap_or(&"1")
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite() && *value > 0.0)
            .ok_or("The curvature graph scale must be finite and positive.")?;
        let mut graph = Self {
            nodes: nodes.clone(),
            density,
            scale,
            curves: Vec::new(),
            strokes: Ok(Vec::new()),
        };
        graph.refresh(scene);
        if graph.curves.is_empty() {
            return Err("Select at least one visible curve for curvature analysis.".into());
        }
        graph.strokes.as_ref().map_err(Clone::clone)?;
        Ok(graph)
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
        self.strokes = self.sample_strokes();
    }

    fn sample_strokes(&self) -> Result<Vec<[Vec3; 2]>, String> {
        if self.curves.len() > MAX_SAMPLES / self.density {
            return Err("Curvature graph exceeds 16,384 samples. Select fewer curves or lower the sample count.".into());
        }
        let mut strokes = Vec::new();
        for curve in &self.curves {
            for sample in curve.curvature_comb(self.density)? {
                let end = sample.point + sample.curvature * self.scale;
                if !end.is_finite() {
                    return Err("The curvature graph scale overflows model coordinates.".into());
                }
                if sample.valid && end != sample.point {
                    strokes.push([sample.point, end]);
                }
            }
        }
        Ok(strokes)
    }

    pub fn curve_count(&self) -> usize {
        self.curves.len()
    }

    pub fn paint(&self, painter: &egui::Painter, projection: &ViewportProjection) {
        if let Ok(strokes) = &self.strokes {
            let stroke = egui::Stroke::new(1.5, egui::Color32::from_rgb(116, 235, 183));
            painter.extend(strokes.iter().filter_map(|&[start, end]| {
                Some(egui::Shape::line_segment(
                    [projection.point(start)?, projection.point(end)?],
                    stroke,
                ))
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mantis_kernel::Plane;

    #[test]
    fn visible_target_and_scale_control_the_viewport_strokes() {
        let node = NodeId(1);
        let circle = |node, radius| SceneItem {
            node,
            geom: SceneGeom::Curve(Arc::new(Curve::Circle {
                plane: Plane::world_xy(),
                radius,
            })),
            locked: false,
        };
        let nodes = BTreeSet::from([node]);
        let scene = [circle(node, 4.0), circle(NodeId(2), 1.0)];
        let mut graph = CurvatureGraph::new(&nodes, &["12", "8"], &scene).unwrap();
        let check = |graph: &CurvatureGraph, length: f64| {
            let strokes = graph.strokes.as_ref().unwrap();
            assert_eq!(strokes.len(), 12);
            assert!(strokes
                .iter()
                .all(|[start, end]| (start.distance(*end) - length).abs() < 1e-12));
        };
        check(&graph, 2.0);
        graph.refresh(&[circle(node, 8.0)]);
        check(&graph, 1.0);
        graph.refresh(&scene[1..]);
        assert!(graph.strokes.unwrap().is_empty());
        assert!(CurvatureGraph::new(&nodes, &["32", "NaN"], &scene).is_err());
        assert!(CurvatureGraph::new(&nodes, &[], &scene[1..]).is_err());
    }
}
