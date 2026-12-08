use crate::state::Document;
use mantis_graph::NodeId;
use mantis_kernel::{BBox, Mat4, Plane, Vec3};
use std::collections::BTreeMap;

pub(super) enum Alignment {
    Left,
    Right,
    Bottom,
    Top,
    HorizontalCenter,
    VerticalCenter,
    Concentric,
}

impl Alignment {
    pub(super) fn parse(value: &str) -> Result<Self, String> {
        match super::normalize(value).as_str() {
            "left" => Ok(Self::Left),
            "right" => Ok(Self::Right),
            "bottom" => Ok(Self::Bottom),
            "top" => Ok(Self::Top),
            "horizcenter" | "horizontalcenter" => Ok(Self::HorizontalCenter),
            "vertcenter" | "verticalcenter" => Ok(Self::VerticalCenter),
            "concentric" => Ok(Self::Concentric),
            _ => Err(
                "Align needs Left, Right, Bottom, Top, HorizCenter, VertCenter, or Concentric."
                    .into(),
            ),
        }
    }

    fn anchor(&self, bounds: BBox) -> Vec3 {
        let center = bounds.min * 0.5 + bounds.max * 0.5;
        match self {
            Self::Left => Vec3::new(bounds.min.x, 0.0, 0.0),
            Self::Right => Vec3::new(bounds.max.x, 0.0, 0.0),
            Self::Bottom => Vec3::new(0.0, bounds.min.y, 0.0),
            Self::Top => Vec3::new(0.0, bounds.max.y, 0.0),
            Self::HorizontalCenter => Vec3::new(center.x, 0.0, 0.0),
            Self::VerticalCenter => Vec3::new(0.0, center.y, 0.0),
            Self::Concentric => Vec3::new(center.x, center.y, 0.0),
        }
    }

    pub(super) fn motions(
        &self,
        doc: &mut Document,
        selection: &[NodeId],
        plane: Plane,
        reference: Option<Vec3>,
    ) -> Result<BTreeMap<NodeId, Vec3>, String> {
        let Vec3 {
            x: xx,
            y: xy,
            z: xz,
        } = plane.x_axis;
        let Vec3 {
            x: yx,
            y: yy,
            z: yz,
        } = plane.y_axis;
        let Vec3 {
            x: zx,
            y: zy,
            z: zz,
        } = plane.normal();
        let coordinates = Mat4([
            [xx, yx, zx, 0.0],
            [xy, yy, zy, 0.0],
            [xz, yz, zz, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ]) * Mat4::translation(-plane.origin);
        let in_frame = (plane != Plane::world_xy()).then_some(&coordinates);
        doc.evaluate();
        let mut overall = BBox::EMPTY;
        let mut anchors = BTreeMap::new();
        for &id in selection {
            let geometry = doc
                .last_eval
                .outputs
                .get(&id)
                .and_then(|ports| ports.first())
                .ok_or("Align needs evaluated geometry on every selected node.")?;
            let bounds = geometry.geometry_bounds(in_frame).map_err(|_| {
                "Align needs points, curves, meshes, or planes on every selected node."
            })?;
            if bounds.is_empty() || !bounds.min.is_finite() || !bounds.max.is_finite() {
                return Err("Align needs finite bounds on every selected node.".into());
            }
            overall = overall.union(bounds);
            anchors.insert(id, self.anchor(bounds));
        }
        let target = self.anchor(reference.map_or(overall, |point| {
            BBox::from_points([&coordinates.transform_point(point)])
        }));
        for anchor in anchors.values_mut() {
            let offset = target - *anchor;
            *anchor = plane.x_axis * offset.x + plane.y_axis * offset.y;
            if !anchor.is_finite() {
                return Err("Align offset exceeds the finite coordinate range.".into());
            }
        }
        Ok(anchors)
    }
}
