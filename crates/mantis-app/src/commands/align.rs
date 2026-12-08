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
        let coordinates = world_to_plane(plane);
        let bounds = selected_bounds(doc, selection, plane, &coordinates, "Align")?;
        let overall = bounds
            .iter()
            .fold(BBox::EMPTY, |overall, (_, bounds)| overall.union(*bounds));
        let target = self.anchor(reference.map_or(overall, |point| {
            BBox::from_points([&coordinates.transform_point(point)])
        }));
        bounds
            .into_iter()
            .map(|(id, bounds)| {
                let offset = target - self.anchor(bounds);
                let motion = plane.x_axis * offset.x + plane.y_axis * offset.y;
                check_motion(id, motion, "Align")
            })
            .collect()
    }
}

fn world_to_plane(plane: Plane) -> Mat4 {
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
    Mat4([
        [xx, yx, zx, 0.0],
        [xy, yy, zy, 0.0],
        [xz, yz, zz, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]) * Mat4::translation(-plane.origin)
}

fn selected_bounds(
    doc: &mut Document,
    selection: &[NodeId],
    plane: Plane,
    coordinates: &Mat4,
    verb: &str,
) -> Result<Vec<(NodeId, BBox)>, String> {
    let in_frame = (plane != Plane::world_xy()).then_some(coordinates);
    doc.evaluate();
    selection
        .iter()
        .map(|&id| {
            let geometry = doc
                .last_eval
                .outputs
                .get(&id)
                .and_then(|ports| ports.first())
                .ok_or_else(|| {
                    format!("{verb} needs evaluated geometry on every selected node.")
                })?;
            let bounds = geometry.geometry_bounds(in_frame).map_err(|_| {
                format!("{verb} needs points, curves, meshes, or planes on every selected node.")
            })?;
            if bounds.is_empty() || !bounds.min.is_finite() || !bounds.max.is_finite() {
                return Err(format!(
                    "{verb} needs finite bounds on every selected node."
                ));
            }
            Ok((id, bounds))
        })
        .collect()
}

fn check_motion(id: NodeId, motion: Vec3, verb: &str) -> Result<(NodeId, Vec3), String> {
    if motion.is_finite() {
        Ok((id, motion))
    } else {
        Err(format!(
            "{verb} offset exceeds the finite coordinate range."
        ))
    }
}

#[derive(Clone, Copy)]
enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    fn coordinate(self, point: Vec3) -> f64 {
        match self {
            Self::X => point.x,
            Self::Y => point.y,
            Self::Z => point.z,
        }
    }

    fn direction(self, plane: Plane) -> Vec3 {
        match self {
            Self::X => plane.x_axis,
            Self::Y => plane.y_axis,
            Self::Z => plane.normal(),
        }
    }
}

pub(super) struct Distribution {
    axis: Axis,
    use_centers: bool,
}

struct Interval {
    min: f64,
    max: f64,
}

impl Interval {
    fn center(&self) -> f64 {
        self.min * 0.5 + self.max * 0.5
    }

    fn length(&self) -> f64 {
        self.max - self.min
    }
}

impl Distribution {
    pub(super) fn parse(axis: &str, mode: Option<&str>) -> Result<Self, String> {
        let axis = match super::normalize(axis).as_str() {
            "x" | "xaxis" => Axis::X,
            "y" | "yaxis" => Axis::Y,
            "z" | "zaxis" => Axis::Z,
            _ => return Err("Distribute needs XAxis, YAxis, or ZAxis.".into()),
        };
        let use_centers = match mode {
            None => false,
            Some(value) if value.eq_ignore_ascii_case("gap") => false,
            Some(value) if value.eq_ignore_ascii_case("center") => true,
            Some(_) => return Err("Distribute spacing must use Gap or Center.".into()),
        };
        Ok(Self { axis, use_centers })
    }

    pub(super) fn motions(
        &self,
        doc: &mut Document,
        selection: &[NodeId],
        plane: Plane,
        distance: Option<f64>,
    ) -> Result<BTreeMap<NodeId, Vec3>, String> {
        if selection.len() < 3 {
            return Err("Select at least three objects for Distribute.".into());
        }
        let coordinates = world_to_plane(plane);
        let bounds = selected_bounds(doc, selection, plane, &coordinates, "Distribute")?;
        let mut intervals: Vec<_> = bounds
            .into_iter()
            .map(|(id, bounds)| {
                (
                    id,
                    Interval {
                        min: self.axis.coordinate(bounds.min),
                        max: self.axis.coordinate(bounds.max),
                    },
                )
            })
            .collect();
        intervals.sort_by(|(_, a), (_, b)| a.center().total_cmp(&b.center()));
        let first = &intervals[0].1;
        let last_index = intervals.len() - 1;
        let last = &intervals[last_index].1;
        let automatic_spacing = || {
            let span = if self.use_centers {
                last.center() - first.center()
            } else {
                let occupied: f64 = intervals.iter().map(|(_, bounds)| bounds.length()).sum();
                last.max - first.min - occupied
            };
            span / last_index as f64
        };
        let distance_value = distance.unwrap_or_else(automatic_spacing);
        if !distance_value.is_finite() || distance.is_some_and(|value| value < 0.0) {
            return Err("Distribute distance must be finite and nonnegative.".into());
        }
        let anchor = |bounds: &Interval| {
            if self.use_centers {
                bounds.center()
            } else {
                bounds.min
            }
        };
        let mut target = anchor(first);
        let direction = self.axis.direction(plane);
        intervals
            .into_iter()
            .enumerate()
            .map(|(index, (id, bounds))| {
                let offset = if index == 0 || index == last_index && distance.is_none() {
                    0.0
                } else {
                    target - anchor(&bounds)
                };
                target += distance_value;
                if !self.use_centers {
                    target += bounds.length();
                }
                check_motion(id, direction * offset, "Distribute")
            })
            .collect()
    }
}
