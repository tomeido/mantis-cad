use super::{SceneGeom, SceneItem, ViewportProjection};
use mantis_graph::NodeId;
use mantis_kernel::solid::{mesh_edge_segments, MeshEdgeKind};
use mantis_kernel::{BBox, Mesh, Vec3};
use std::collections::BTreeSet;
use std::sync::Arc;

const MAX_SEGMENTS: usize = 20_000;

pub(super) struct EdgeOverlay {
    pub(super) nodes: BTreeSet<NodeId>,
    pub(super) kind: MeshEdgeKind,
    pub(super) tolerance: f64,
    meshes: Vec<Arc<Mesh>>,
    segments: Result<Vec<[Vec3; 2]>, String>,
    focused: Option<usize>,
}

impl EdgeOverlay {
    pub fn new(
        nodes: &BTreeSet<NodeId>,
        args: &[&str],
        scene: &[SceneItem],
    ) -> Result<Self, String> {
        let (mode, tolerance) = match args {
            [] => ("naked", 1e-7),
            [mode] => (*mode, 1e-7),
            [mode, tolerance] => (
                *mode,
                tolerance
                    .parse::<f64>()
                    .ok()
                    .filter(|value| (1e-9..=1.0).contains(value))
                    .ok_or("Use an edge tolerance from 1e-9 to 1 model unit.")?,
            ),
            _ => {
                return Err(
                    "Use ShowEdges Naked, NonManifold, or All with an optional tolerance.".into(),
                )
            }
        };
        let kind = match mode.to_ascii_lowercase().as_str() {
            "naked" => MeshEdgeKind::Naked,
            "nonmanifold" | "non-manifold" => MeshEdgeKind::NonManifold,
            "all" => MeshEdgeKind::All,
            _ => return Err("Use ShowEdges Naked, NonManifold, or All.".into()),
        };
        Self::with_kind(nodes, kind, tolerance, scene)
    }

    pub fn with_kind(
        nodes: &BTreeSet<NodeId>,
        kind: MeshEdgeKind,
        tolerance: f64,
        scene: &[SceneItem],
    ) -> Result<Self, String> {
        let mut overlay = Self {
            nodes: nodes.clone(),
            kind,
            tolerance,
            meshes: Vec::new(),
            segments: Ok(Vec::new()),
            focused: None,
        };
        overlay.refresh(scene);
        if overlay.meshes.is_empty() {
            return Err("Select at least one visible mesh to display its edges.".into());
        }
        if let Err(error) = &overlay.segments {
            return Err(error.clone());
        }
        Ok(overlay)
    }

    pub fn refresh(&mut self, scene: &[SceneItem]) {
        let meshes: Vec<_> = scene
            .iter()
            .filter_map(|item| match &item.geom {
                SceneGeom::Mesh(mesh) if self.nodes.contains(&item.node) => Some(Arc::clone(mesh)),
                _ => None,
            })
            .collect();
        if meshes.len() == self.meshes.len()
            && meshes
                .iter()
                .zip(&self.meshes)
                .all(|(mesh, cached)| Arc::ptr_eq(mesh, cached))
        {
            return;
        }
        self.meshes = meshes;
        self.focused = None;
        self.segments = self
            .meshes
            .iter()
            .try_fold(Vec::new(), |mut segments, mesh| {
                let edges = mesh_edge_segments(mesh, self.kind, self.tolerance)?;
                if segments.len() + edges.len() > MAX_SEGMENTS {
                    return Err(format!(
                        "Edge display exceeds {MAX_SEGMENTS} edges. Select fewer meshes."
                    ));
                }
                segments.extend(edges);
                Ok(segments)
            });
    }

    pub fn status(&self) -> String {
        match &self.segments {
            Err(error) => error.clone(),
            Ok(segments) => {
                let label = match self.kind {
                    MeshEdgeKind::All => "mesh edges",
                    MeshEdgeKind::Naked => "naked edges",
                    MeshEdgeKind::NonManifold => "non-manifold edges",
                };
                format!("{} {label}", segments.len())
            }
        }
    }

    pub fn zoom(&mut self, args: &[&str]) -> Result<(BBox, String), String> {
        let mode = match args {
            [] => "current".to_owned(),
            [mode] => mode.to_ascii_lowercase(),
            _ => return Err("Use All, Current, Next, or Previous to frame edges.".into()),
        };
        let segments = self.segments.as_ref().map_err(Clone::clone)?;
        let count = segments.len();
        if count == 0 {
            return Err(format!("Found {} in the selected meshes.", self.status()));
        }
        let focused = match mode.as_str() {
            "all" => None,
            "current" => Some(self.focused.unwrap_or(0)),
            "next" => Some(self.focused.map_or(0, |index| (index + 1) % count)),
            "previous" => Some(
                self.focused
                    .map_or(count - 1, |index| (index + count - 1) % count),
            ),
            _ => return Err("Use All, Current, Next, or Previous to frame edges.".into()),
        };
        let (bounds, message) = if let Some(index) = focused {
            let bounds = BBox::from_points(&segments[index]);
            (bounds, format!("Framed edge {} of {count}.", index + 1))
        } else {
            let mut bounds = BBox::EMPTY;
            for point in segments.iter().flatten() {
                bounds.include(*point);
            }
            (bounds, format!("Framed {}.", self.status()))
        };
        self.focused = focused;
        Ok((bounds, message))
    }

    pub fn paint(&self, painter: &egui::Painter, projection: &ViewportProjection) {
        if let Ok(segments) = &self.segments {
            let stroke = egui::Stroke::new(2.0, egui::Color32::from_rgb(245, 107, 159));
            painter.extend(
                segments
                    .iter()
                    .enumerate()
                    .filter_map(|(index, &[start, end])| {
                        if self.focused == Some(index) {
                            return None;
                        }
                        Some(egui::Shape::line_segment(
                            [projection.point(start)?, projection.point(end)?],
                            stroke,
                        ))
                    }),
            );
            if let Some([start, end]) = self.focused.and_then(|index| segments.get(index)).copied()
            {
                if let (Some(start), Some(end)) = (projection.point(start), projection.point(end)) {
                    painter.line_segment(
                        [start, end],
                        egui::Stroke::new(3.0, egui::Color32::from_rgb(255, 203, 109)),
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mantis_kernel::Plane;

    #[test]
    fn overlay_refreshes_when_its_target_mesh_changes_or_is_hidden() {
        let node = NodeId(1);
        let other = NodeId(2);
        let solid = Mesh::box_mesh(&Plane::world_xy(), 2.0, 2.0, 2.0);
        let mut open = solid.clone();
        open.indices.drain(..2);
        let solid = Arc::new(solid);
        let open = Arc::new(open);
        let item = |node, mesh: &Arc<Mesh>| SceneItem {
            locked: false,
            node,
            geom: SceneGeom::Mesh(Arc::clone(mesh)),
        };
        let mut edges =
            EdgeOverlay::new(&BTreeSet::from([node]), &[], &[item(node, &open)]).unwrap();
        assert_eq!(edges.status(), "4 naked edges");
        edges.refresh(&[item(node, &solid)]);
        assert_eq!(edges.status(), "0 naked edges");
        edges.refresh(&[item(node, &open)]);
        assert_eq!(edges.status(), "4 naked edges");
        edges.refresh(&[item(other, &open)]);
        assert_eq!(edges.status(), "0 naked edges");
    }
}
