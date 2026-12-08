use super::{SceneGeom, SceneItem, ViewportProjection};
use mantis_graph::NodeId;
use mantis_kernel::solid::{mesh_edge_segments, MeshEdgeKind};
use mantis_kernel::{Mesh, Vec3};
use std::collections::BTreeSet;
use std::sync::Arc;

const MAX_SEGMENTS: usize = 20_000;

pub(super) struct EdgeOverlay {
    nodes: BTreeSet<NodeId>,
    kind: MeshEdgeKind,
    tolerance: f64,
    meshes: Vec<Arc<Mesh>>,
    segments: Result<Vec<[Vec3; 2]>, String>,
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
        let mut overlay = Self {
            nodes: nodes.clone(),
            kind,
            tolerance,
            meshes: Vec::new(),
            segments: Ok(Vec::new()),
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

    pub fn paint(&self, painter: &egui::Painter, projection: &ViewportProjection) {
        if let Ok(segments) = &self.segments {
            let stroke = egui::Stroke::new(2.0, egui::Color32::from_rgb(245, 107, 159));
            painter.extend(segments.iter().filter_map(|&[start, end]| {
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
    fn overlay_refreshes_when_its_target_mesh_changes_or_is_hidden() {
        let node = NodeId(1);
        let other = NodeId(2);
        let solid = Mesh::box_mesh(&Plane::world_xy(), 2.0, 2.0, 2.0);
        let mut open = solid.clone();
        open.indices.drain(..2);
        let solid = Arc::new(solid);
        let open = Arc::new(open);
        let item = |node, mesh: &Arc<Mesh>| SceneItem {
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
