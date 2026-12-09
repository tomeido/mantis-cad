use super::{BatchMode, CpuBatch, SceneGeom, SceneItem};
use mantis_graph::NodeId;
use mantis_kernel::{Mesh, Vec3};
use std::collections::BTreeSet;

const COLORS: [[u8; 3]; 3] = [[242, 105, 115], [234, 192, 99], [86, 192, 239]];

pub(super) struct DraftAngle {
    nodes: BTreeSet<NodeId>,
    degrees: [f64; 2],
    normal_limits: [f64; 2],
    direction: Vec3,
}

impl DraftAngle {
    pub fn new(
        nodes: &BTreeSet<NodeId>,
        options: &[&str],
        cplane_normal: Vec3,
        view_direction: Vec3,
        scene: &[SceneItem],
    ) -> Result<Self, String> {
        let (degrees, direction) = match options {
            [] => ([-3.0, 3.0], Vec3::Z),
            [lower, upper, rest @ ..] => {
                let degrees = [parse_number(lower)?, parse_number(upper)?];
                let direction = match rest {
                    [] => Vec3::Z,
                    [mode] if mode.eq_ignore_ascii_case("worldz") => Vec3::Z,
                    [mode] if mode.eq_ignore_ascii_case("cplanez") => cplane_normal,
                    [mode] if mode.eq_ignore_ascii_case("view") => view_direction,
                    [x, y, z] => Vec3::new(parse_number(x)?, parse_number(y)?, parse_number(z)?),
                    _ => return Err("Choose WorldZ, CPlaneZ, View, or a direction vector.".into()),
                };
                (degrees, direction)
            }
            _ => return Err("Supply a lower and upper draft angle in degrees.".into()),
        };
        if !(-90.0..=0.0).contains(&degrees[0]) || !(0.0..=90.0).contains(&degrees[1]) {
            return Err(
                "Use a lower draft angle from −90° to 0° and an upper angle from 0° to 90°.".into(),
            );
        }
        let direction = normalize(direction).ok_or("Supply a nonzero, finite pull direction.")?;
        if !scene.iter().any(|item| {
            nodes.contains(&item.node)
                && matches!(&item.geom, SceneGeom::Mesh(mesh) if mesh.triangle_count() > 0)
        }) {
            return Err(
                "Select at least one visible surface or mesh for draft angle analysis.".into(),
            );
        }
        Ok(Self {
            nodes: nodes.clone(),
            degrees,
            // Signed draft is the angle above the plane of the face.
            normal_limits: degrees.map(|angle| angle.to_radians().sin()),
            direction,
        })
    }

    pub fn contains(&self, node: NodeId) -> bool {
        self.nodes.contains(&node)
    }

    pub fn batches() -> [CpuBatch; 3] {
        COLORS.map(|[r, g, b]| {
            let c = |value| f32::from(value) / 255.0;
            CpuBatch::new(BatchMode::Triangles, [c(r), c(g), c(b), 1.0], false)
        })
    }

    pub fn append(&self, mesh: &Mesh, batches: &mut [CpuBatch; 3]) {
        for triangle in &mesh.indices {
            let [Some(&a), Some(&b), Some(&c)] =
                triangle.map(|index| mesh.positions.get(index as usize))
            else {
                continue;
            };
            let Some(normal) = normalize((b - a).cross(c - a)) else {
                continue;
            };
            let signed = normal.dot(self.direction).clamp(-1.0, 1.0);
            let bucket = if signed < self.normal_limits[0] {
                0
            } else if signed > self.normal_limits[1] {
                2
            } else {
                1
            };
            for vertex in [a, b, c] {
                batches[bucket].push_vertex(vertex, normal);
            }
        }
    }

    pub fn paint_legend(&self, painter: &egui::Painter, rect: egui::Rect) {
        let [lower, upper] = self.degrees;
        let labels = [
            format!("Below {lower}°"),
            format!("{lower}° to {upper}°"),
            format!("Above {upper}°"),
        ];
        let font = egui::FontId::proportional(12.0);
        let mut cursor = rect.left_top() + egui::vec2(8.0, 27.0);
        for ([r, g, b], label) in COLORS.into_iter().zip(labels) {
            let color = egui::Color32::from_rgb(r, g, b);
            let galley = painter.layout_no_wrap(label, font.clone(), color);
            if cursor.x + galley.size().x + 12.0 > rect.right() && cursor.x > rect.left() + 8.0 {
                cursor = egui::pos2(rect.left() + 8.0, cursor.y + 16.0);
            }
            painter.rect_filled(
                egui::Rect::from_min_size(cursor + egui::vec2(0.0, 3.0), egui::vec2(8.0, 8.0)),
                2.0,
                color,
            );
            let width = galley.size().x;
            painter.galley(cursor + egui::vec2(12.0, 0.0), galley, color);
            cursor.x += width + 24.0;
        }
    }
}

fn parse_number(value: &str) -> Result<f64, String> {
    value
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
        .ok_or_else(|| format!("'{value}' must be a finite number."))
}

fn normalize(direction: Vec3) -> Option<Vec3> {
    let length = direction.x.hypot(direction.y).hypot(direction.z);
    (length.is_finite() && length > 0.0).then(|| direction / length)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mantis_kernel::Plane;
    use std::sync::Arc;

    #[test]
    fn classifies_signed_draft_and_reverses_it_with_the_pull_direction() {
        let shape = Arc::new(Mesh::box_mesh(&Plane::world_xy(), 2.0, 3.0, 4.0));
        let node = NodeId(1);
        let scene = [SceneItem {
            node,
            locked: false,
            geom: SceneGeom::Mesh(shape.clone()),
        }];
        let selection = BTreeSet::from([node]);
        let forward = DraftAngle::new(&selection, &[], Vec3::Z, Vec3::Z, &scene).unwrap();
        let reversed = DraftAngle::new(
            &selection,
            &["-3", "3", "0", "0", "-4"],
            Vec3::Z,
            Vec3::Z,
            &scene,
        )
        .unwrap();
        let build = |analysis: DraftAngle| {
            let mut batches = DraftAngle::batches();
            analysis.append(&shape, &mut batches);
            assert_eq!(
                batches.each_ref().map(|batch| batch.vertex_count()),
                [6, 24, 6]
            );
            batches
        };
        let forward = build(forward);
        let reversed = build(reversed);
        assert_eq!(forward[0].vertices, reversed[2].vertices);
        assert_eq!(forward[2].vertices, reversed[0].vertices);
        assert!(forward[0].vertices[2] < forward[2].vertices[2]);
        assert!(DraftAngle::new(&selection, &["3", "1"], Vec3::Z, Vec3::Z, &scene).is_err());
        assert!(DraftAngle::new(
            &selection,
            &["-3", "3", "0", "0", "0"],
            Vec3::Z,
            Vec3::Z,
            &scene
        )
        .is_err());
    }
}
