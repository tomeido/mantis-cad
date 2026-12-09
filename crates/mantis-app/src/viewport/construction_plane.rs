use super::{Camera, CameraView, ViewportPanel};
use crate::workspace::validate_construction_plane;
use mantis_kernel::{BBox, Curve, Mat4, Mesh, Plane, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};

pub type ConstructionPlanes = BTreeMap<CameraView, Plane>;

#[derive(Default)]
pub(super) struct ConstructionPlaneHistory {
    previous: VecDeque<Option<Plane>>,
    next: Vec<Option<Plane>>,
}

impl ConstructionPlaneHistory {
    pub fn record(&mut self, current: Option<Plane>) {
        const MAX_PLANE_HISTORY: usize = 64;
        if self.previous.len() == MAX_PLANE_HISTORY {
            self.previous.pop_front();
        }
        self.previous.push_back(current);
        self.next.clear();
    }

    pub fn undo(&mut self, current: Option<Plane>) -> Option<Option<Plane>> {
        let plane = self.previous.pop_back()?;
        self.next.push(current);
        Some(plane)
    }

    pub fn redo(&mut self, current: Option<Plane>) -> Option<Option<Plane>> {
        let plane = self.next.pop()?;
        self.previous.push_back(current);
        Some(plane)
    }
}

const MAX_NAMED_CPLANES: usize = 64;
const NAMED_CPLANE_HELP: &str =
    "Use NamedCPlane list, or save, update, restore, or delete followed by a name.";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct NamedConstructionPlane {
    name: String,
    plane: Plane,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NamedConstructionPlanes(BTreeMap<String, NamedConstructionPlane>);

fn check_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        return Err("Use a construction plane name with 1 to 64 characters.".into());
    }
    Ok(())
}

impl NamedConstructionPlanes {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.0.len() > MAX_NAMED_CPLANES {
            return Err(format!(
                "A workspace can save up to {MAX_NAMED_CPLANES} named construction planes."
            ));
        }
        for (key, entry) in &self.0 {
            check_name(&entry.name)?;
            if *key != entry.name.to_lowercase()
                || entry.name.split_whitespace().collect::<Vec<_>>().join(" ") != entry.name
            {
                return Err("Workspace contains an invalid named construction plane key.".into());
            }
            validate_construction_plane(&entry.plane)?;
        }
        Ok(())
    }

    pub(super) fn menu_entries(&self, current: Plane) -> impl Iterator<Item = (&str, bool)> {
        self.0
            .values()
            .map(move |entry| (entry.name.as_str(), entry.plane == current))
    }
}

impl ViewportPanel {
    pub fn copy_cplane_command(&mut self, args: &[&str]) -> Result<String, String> {
        if !args.is_empty() {
            return Err("Use CopyCPlaneToAll to copy the active construction plane.".into());
        }
        let active = self.construction_plane();
        self.change_all_construction_planes(|_| active)?;
        Ok("Copied the active construction plane to all views.".into())
    }

    pub(super) fn move_all_construction_planes(
        &mut self,
        coordinates_xyz: &[&str],
        through: bool,
    ) -> Result<(), String> {
        if coordinates_xyz.len() != 3 {
            return Err("Use CPlane All x y z or CPlane Through All x y z.".into());
        }
        let target = coordinates(coordinates_xyz)?;
        self.change_all_construction_planes(|plane| {
            let origin = if through {
                let normal = plane.normal();
                plane.origin + normal * (target - plane.origin).dot(normal)
            } else {
                target
            };
            Plane { origin, ..plane }
        })
    }

    fn change_all_construction_planes(
        &mut self,
        change: impl Fn(Plane) -> Plane,
    ) -> Result<(), String> {
        let worlds = CameraView::ALL.map(|view| {
            let previous = self.construction_planes.get(&view).copied();
            let current = previous.unwrap_or_else(|| default_plane(view));
            (view, previous, current, change(current))
        });
        let plan = self.camera.plan.map(|plan| change(plan.construction_plane));
        for next in worlds.iter().map(|(_, _, _, next)| next).chain(plan.iter()) {
            validate_construction_plane(next).map_err(|_| {
                "The construction plane exceeds the supported coordinates or has invalid axes."
            })?;
        }

        for (view, previous, current, next) in worlds {
            if current != next {
                self.construction_plane_history
                    .entry(Some(view))
                    .or_default()
                    .record(previous);
                self.construction_planes.insert(view, next);
            }
        }
        if let Some(plane) = plan {
            self.apply_construction_plane(Some(plane));
        } else {
            self.cancel_drawing();
        }
        Ok(())
    }

    pub fn named_cplane_command(&mut self, args: &[&str]) -> Result<String, String> {
        if args.is_empty() || matches!(args, [action] if action.eq_ignore_ascii_case("list")) {
            let names: Vec<_> = self
                .named_construction_planes
                .0
                .values()
                .map(|entry| entry.name.as_str())
                .collect();
            return Ok(if names.is_empty() {
                "No named construction planes saved.".into()
            } else {
                format!("Saved construction planes\n{}", names.join(", "))
            });
        }
        let [action, name @ ..] = args else {
            return Err(NAMED_CPLANE_HELP.into());
        };
        if name.is_empty() {
            return Err(NAMED_CPLANE_HELP.into());
        }
        let name = name.join(" ");
        check_name(&name)?;
        let key = name.to_lowercase();
        let current = self.construction_plane();
        let planes = &mut self.named_construction_planes.0;
        let missing = || format!("Named construction plane ‘{name}’ was not found.");
        match action.to_ascii_lowercase().as_str() {
            "save" => {
                if let Some(entry) = planes.get(&key) {
                    return Err(format!(
                        "Construction plane ‘{}’ exists. Use NamedCPlane update to replace it.",
                        entry.name
                    ));
                }
                if planes.len() >= MAX_NAMED_CPLANES {
                    return Err(format!(
                        "A workspace can save up to {MAX_NAMED_CPLANES} named construction planes."
                    ));
                }
                let message = format!("Saved construction plane ‘{name}’.");
                planes.insert(
                    key,
                    NamedConstructionPlane {
                        name,
                        plane: current,
                    },
                );
                Ok(message)
            }
            "update" => {
                let entry = planes.get_mut(&key).ok_or_else(missing)?;
                entry.plane = current;
                Ok(format!("Updated construction plane ‘{}’.", entry.name))
            }
            "restore" => {
                let entry = planes.get(&key).ok_or_else(missing)?;
                let message = format!("Restored construction plane ‘{}’.", entry.name);
                let plane = entry.plane;
                self.apply_construction_plane(Some(plane));
                Ok(message)
            }
            "delete" => {
                let entry = planes.remove(&key).ok_or_else(missing)?;
                Ok(format!("Deleted construction plane ‘{}’.", entry.name))
            }
            _ => Err(NAMED_CPLANE_HELP.into()),
        }
    }
}

pub(super) fn perpendicular_to_curve(
    curve: &Curve,
    parameter: f64,
    current: Plane,
) -> Result<Plane, String> {
    let normal = curve.tangent_at(parameter);
    if normal == Vec3::ZERO || !normal.is_finite() {
        return Err("The curve needs a tangent at the chosen parameter.".into());
    }
    let x_axis = projected_axis(normal, [current.x_axis, current.y_axis])
        .ok_or("The selected curve cannot orient the construction plane.")?;
    let plane = Plane {
        origin: curve.point_at(parameter),
        x_axis,
        y_axis: normal.cross(x_axis).normalized(),
    };
    validate_construction_plane(&plane)?;
    Ok(plane)
}

fn projected_axis(normal: Vec3, guides: [Vec3; 2]) -> Option<Vec3> {
    guides
        .into_iter()
        .map(|axis| axis - normal * axis.dot(normal))
        .find(|axis| axis.length_sq() > 1e-16)
        .map(Vec3::normalized)
}

pub(super) fn aligned_to_circular_curve(curve: &Curve) -> Result<Plane, String> {
    let (plane, angle, direction) = match curve {
        Curve::Circle { plane, .. } => (plane, 0.0, 1.0),
        Curve::Arc {
            plane,
            start_angle,
            end_angle,
            ..
        } => (plane, *start_angle, (end_angle - start_angle).signum()),
        _ => return Err("CPlane Object supports circles, arcs, and planar surfaces.".into()),
    };
    let (sin, cos) = angle.sin_cos();
    let x_axis = (plane.x_axis * cos + plane.y_axis * sin).normalized();
    let aligned = Plane {
        origin: plane.origin,
        x_axis,
        y_axis: plane.normal().cross(x_axis) * direction,
    };
    validate_construction_plane(&aligned)?;
    Ok(aligned)
}

pub(super) fn aligned_to_planar_mesh(mesh: &Mesh, current: Plane) -> Result<Plane, String> {
    const UNSUPPORTED: &str = "CPlane Object needs a nondegenerate planar surface.";
    let (_, origin) = mesh.area_properties().map_err(|_| UNSUPPORTED)?;
    let normal = mesh
        .indices
        .iter()
        .map(|indices| indices.map(|index| mesh.positions[index as usize]))
        .map(|[a, b, c]| {
            (b - a)
                .normalized()
                .cross((c - a).normalized())
                .normalized()
        })
        .find(|normal| *normal != Vec3::ZERO)
        .ok_or(UNSUPPORTED)?;
    let mut positions = mesh
        .indices
        .iter()
        .flatten()
        .map(|&index| &mesh.positions[index as usize]);
    let scale = BBox::from_points(positions.clone()).diagonal();
    let tolerance = (scale * 1e-8).max(1e-10);
    if positions.any(|point| (*point - origin).dot(normal).abs() > tolerance) {
        return Err(UNSUPPORTED.into());
    }
    let x_axis = projected_axis(normal, [current.x_axis, current.y_axis]).ok_or(UNSUPPORTED)?;
    let plane = Plane {
        origin,
        x_axis,
        y_axis: normal.cross(x_axis),
    };
    validate_construction_plane(&plane)?;
    Ok(plane)
}

pub(super) fn aligned_to_mesh_face([a, b, c]: [Vec3; 3], current: Plane) -> Option<Plane> {
    let normal = (b - a).cross(c - a).normalized();
    if normal == Vec3::ZERO {
        return None;
    }
    let x_axis = projected_axis(normal, [current.x_axis, current.y_axis])?;
    let plane = Plane {
        origin: a + ((b - a) + (c - a)) / 3.0,
        x_axis,
        y_axis: normal.cross(x_axis),
    };
    validate_construction_plane(&plane).ok()?;
    Some(plane)
}

pub(super) fn default_plane(view: CameraView) -> Plane {
    let (x_axis, y_axis) = match view {
        CameraView::Front | CameraView::Back => (Vec3::X, -Vec3::Z),
        CameraView::Right | CameraView::Left => (-Vec3::Z, Vec3::Y),
        _ => (Vec3::X, Vec3::Y),
    };
    Plane {
        origin: Vec3::ZERO,
        x_axis,
        y_axis,
    }
}

pub(super) fn transform(plane: &Plane) -> Mat4 {
    let x = plane.x_axis;
    let y = plane.y_axis;
    let z = plane.normal();
    let p = plane.origin;
    Mat4([
        [x.x, x.y, x.z, 0.0],
        [y.x, y.y, y.z, 0.0],
        [z.x, z.y, z.z, 0.0],
        [p.x, p.y, p.z, 1.0],
    ])
}

fn coordinate(value: &str) -> Result<f64, String> {
    value
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite() && value.abs() <= 1.0e9)
        .ok_or_else(|| format!("'{value}' is not a finite coordinate within ±1,000,000,000."))
}

fn coordinates(values: &[&str]) -> Result<Vec3, String> {
    Ok(Vec3::new(
        coordinate(values[0])?,
        coordinate(values[1])?,
        coordinate(values[2])?,
    ))
}

fn axis_plane(mode: &str, points: &[&str], current: Plane) -> Result<Plane, String> {
    if points.len() != 6 {
        return Err("Use CPlane XAxis, ZAxis, or Vertical with origin and direction points x1 y1 z1 x2 y2 z2.".into());
    }
    let origin = coordinates(&points[..3])?;
    let endpoint = coordinates(&points[3..])?;
    let direction = (endpoint - origin).normalized();
    if direction == Vec3::ZERO {
        return Err("The construction plane direction needs two distinct points.".into());
    }
    let (x_axis, y_axis) = match mode {
        "xaxis" => (
            direction,
            projected_axis(direction, [current.y_axis, current.normal()])
                .ok_or("The chosen direction cannot orient the construction plane.")?,
        ),
        "zaxis" => {
            let x_axis = projected_axis(direction, [current.x_axis, current.y_axis])
                .ok_or("The chosen direction cannot orient the construction plane.")?;
            (x_axis, direction.cross(x_axis))
        }
        _ => {
            let up = current.normal();
            let x_axis = projected_axis(up, [direction, Vec3::ZERO])
                .ok_or("Choose a direction along the current construction plane for Vertical.")?;
            (x_axis, up)
        }
    };
    Ok(Plane {
        origin,
        x_axis,
        y_axis,
    })
}

fn rotated_plane(options: &[&str], current: Plane) -> Result<Plane, String> {
    const USAGE: &str = "Use CPlane Rotate degrees with optional axis points x1 y1 z1 x2 y2 z2.";
    let [degrees, points @ ..] = options else {
        return Err(USAGE.into());
    };
    let (origin, direction) = match points {
        [] => (current.origin, current.normal()),
        [_, _, _, _, _, _] => {
            let start = coordinates(&points[..3])?;
            let end = coordinates(&points[3..])?;
            let direction = (end - start).normalized();
            if direction == Vec3::ZERO {
                return Err(
                    "The construction plane rotation needs two distinct axis points.".into(),
                );
            }
            (start, direction)
        }
        _ => return Err(USAGE.into()),
    };
    let angle = coordinate(degrees)?.rem_euclid(360.0).to_radians();
    let rotation = Mat4::rotation_axis(origin, direction, angle);
    Ok(Plane {
        origin: rotation.transform_point(current.origin),
        x_axis: rotation.transform_vector(current.x_axis),
        y_axis: rotation.transform_vector(current.y_axis),
    })
}

pub(super) fn from_command(
    args: &[&str],
    current: Plane,
    camera: Camera,
) -> Result<Option<Plane>, String> {
    let plane = match args.split_first() {
        Some((mode, [])) if mode.eq_ignore_ascii_case("reset") => return Ok(None),
        Some((mode, args)) if mode.eq_ignore_ascii_case("rotate") => rotated_plane(args, current)?,
        Some((mode, args))
            if ["xaxis", "zaxis", "vertical"]
                .iter()
                .any(|axis| mode.eq_ignore_ascii_case(axis)) =>
        {
            axis_plane(&mode.to_ascii_lowercase(), args, current)?
        }
        Some((mode, [])) if mode.eq_ignore_ascii_case("view") => Plane {
            origin: current.origin,
            x_axis: camera.right(),
            y_axis: camera.up(),
        },
        Some((mode, [name])) if mode.eq_ignore_ascii_case("world") => {
            let view = CameraView::ALL
                .into_iter()
                .find(|view| !view.is_perspective() && view.label().eq_ignore_ascii_case(name))
                .ok_or("Use CPlane World with Top, Bottom, Front, Back, Right, or Left.")?;
            let standard = Camera {
                view,
                ..Camera::default()
            };
            Plane {
                origin: Vec3::ZERO,
                x_axis: standard.right(),
                y_axis: standard.up(),
            }
        }
        Some((mode, [offset])) if mode.eq_ignore_ascii_case("elevation") => Plane {
            origin: current.origin + current.normal() * coordinate(offset)?,
            ..current
        },
        Some((mode, xyz)) if mode.eq_ignore_ascii_case("through") && xyz.len() == 3 => {
            let normal = current.normal();
            Plane {
                origin: current.origin + normal * (coordinates(xyz)? - current.origin).dot(normal),
                ..current
            }
        }
        Some((mode, xyz)) if mode.eq_ignore_ascii_case("origin") && xyz.len() == 3 => Plane {
            origin: coordinates(xyz)?,
            ..current
        },
        Some((mode, xyz)) if mode.eq_ignore_ascii_case("3point") && xyz.len() == 9 => {
            Plane::from_points(
                coordinates(&xyz[..3])?,
                coordinates(&xyz[3..6])?,
                coordinates(&xyz[6..])?,
            )
            .ok_or("CPlane 3Point needs three distinct, noncollinear points.")?
        }
        _ => {
            return Err(
                "Use CPlane 3Point, XAxis, ZAxis, Vertical, Curve, Object, Origin, View, World, Elevation, Through, Rotate, Reset, Undo, or Redo."
                    .into(),
            )
        }
    };
    validate_construction_plane(&plane).map_err(|_| {
        "The construction plane exceeds the supported coordinates or has invalid axes."
    })?;
    Ok(Some(plane))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn construction_plane_presets_and_offsets_keep_the_current_camera() {
        let mut viewport = ViewportPanel::new();
        let camera = viewport.camera;
        viewport
            .set_construction_plane(&["World", "Front"])
            .unwrap();
        let front = viewport.construction_plane();
        assert_eq!(front.origin, Vec3::ZERO);
        assert_eq!(front.x_axis, Vec3::X);
        assert_eq!(front.y_axis, Vec3::Z);
        viewport
            .set_construction_plane(&["Elevation", "3"])
            .unwrap();
        assert_eq!(viewport.construction_plane().origin, -Vec3::Y * 3.0);
        viewport
            .set_construction_plane(&["Through", "6", "-5", "4"])
            .unwrap();
        let shifted = viewport.construction_plane();
        assert_eq!(shifted.origin, -Vec3::Y * 5.0);
        assert_eq!(shifted.x_axis, front.x_axis);
        assert_eq!(shifted.y_axis, front.y_axis);
        viewport.set_construction_plane(&["View"]).unwrap();
        let aligned = viewport.construction_plane();
        assert_eq!(aligned.origin, shifted.origin);
        assert_eq!(aligned.x_axis, camera.right());
        assert_eq!(aligned.y_axis, camera.up());
        assert_eq!(viewport.camera, camera);
        assert!(viewport
            .set_construction_plane(&["World", "Perspective"])
            .is_err());
        assert!(viewport
            .set_construction_plane(&["Elevation", "1e12"])
            .is_err());
        assert_eq!(viewport.construction_plane(), aligned);
    }

    #[test]
    fn rotates_the_construction_plane_around_its_normal_or_a_world_axis() {
        let mut viewport = ViewportPanel::new();
        let camera = viewport.camera;
        viewport.set_construction_plane(&["Rotate", "90"]).unwrap();
        let first = viewport.construction_plane();
        assert_eq!(first.origin, Vec3::ZERO);
        assert!(first.x_axis.distance(Vec3::Y) < 1e-9);
        assert!(first.y_axis.distance(-Vec3::X) < 1e-9);
        viewport
            .set_construction_plane(&["Rotate", "90", "1", "0", "0", "1", "0", "1"])
            .unwrap();
        let second = viewport.construction_plane();
        assert!(second.origin.distance(Vec3::new(1.0, -1.0, 0.0)) < 1e-9);
        assert!(second.x_axis.distance(-Vec3::X) < 1e-9);
        assert!(second.y_axis.distance(-Vec3::Y) < 1e-9);
        assert_eq!(viewport.camera, camera);
        assert!(viewport
            .set_construction_plane(&["Rotate", "90", "1", "0", "0", "1", "0", "0"])
            .is_err());
        assert_eq!(viewport.construction_plane(), second);
        viewport.set_construction_plane(&["Undo"]).unwrap();
        assert_eq!(viewport.construction_plane(), first);
    }

    #[test]
    fn axis_construction_planes_use_the_requested_direction_and_current_axes() {
        let mut viewport = ViewportPanel::new();
        let camera = viewport.camera;
        viewport
            .set_construction_plane(&["ZAxis", "2", "3", "4", "3", "3", "4"])
            .unwrap();
        let z_axis_plane = viewport.construction_plane();
        assert_eq!(z_axis_plane.origin, Vec3::new(2.0, 3.0, 4.0));
        assert_eq!(z_axis_plane.x_axis, Vec3::Y);
        assert_eq!(z_axis_plane.y_axis, Vec3::Z);
        assert_eq!(z_axis_plane.normal(), Vec3::X);
        viewport
            .set_construction_plane(&["XAxis", "0", "0", "0", "0", "0", "1"])
            .unwrap();
        let x_axis_plane = viewport.construction_plane();
        assert_eq!(x_axis_plane.x_axis, Vec3::Z);
        assert_eq!(x_axis_plane.y_axis, Vec3::X);
        assert!(viewport
            .set_construction_plane(&["Vertical", "0", "0", "0", "0", "1", "0"])
            .is_err());
        assert!(viewport
            .set_construction_plane(&["ZAxis", "0", "0", "0", "0", "0", "0"])
            .is_err());
        assert_eq!(viewport.construction_plane(), x_axis_plane);
        viewport
            .set_construction_plane(&["Vertical", "0", "0", "2", "3", "1", "2"])
            .unwrap();
        let vertical = viewport.construction_plane();
        assert_eq!(vertical.origin, Vec3::Z * 2.0);
        assert_eq!(vertical.x_axis, Vec3::X);
        assert_eq!(vertical.y_axis, Vec3::Y);
        assert_eq!(vertical.normal().dot(x_axis_plane.normal()), 0.0);
        assert_eq!(viewport.camera, camera);
        viewport.set_construction_plane(&["Undo"]).unwrap();
        assert_eq!(viewport.construction_plane(), x_axis_plane);
    }

    #[test]
    fn construction_plane_undo_and_redo_follow_each_view_independently() {
        let mut viewport = ViewportPanel::new();
        viewport.view_command("SetView", &["World", "Top"]).unwrap();
        viewport
            .set_construction_plane(&["Elevation", "2"])
            .unwrap();
        assert_eq!(viewport.construction_plane().origin, Vec3::Z * 2.0);
        viewport
            .view_command("SetView", &["World", "Perspective"])
            .unwrap();
        assert!(viewport.set_construction_plane(&["Undo"]).is_err());
        viewport.view_command("SetView", &["World", "Top"]).unwrap();
        let camera = viewport.camera;
        viewport
            .set_construction_plane(&["Elevation", "3"])
            .unwrap();
        viewport.set_construction_plane(&["Undo"]).unwrap();
        assert_eq!(viewport.construction_plane().origin, Vec3::Z * 2.0);
        viewport.set_construction_plane(&["Redo"]).unwrap();
        assert_eq!(viewport.construction_plane().origin, Vec3::Z * 5.0);
        viewport.set_construction_plane(&["Undo"]).unwrap();
        viewport
            .set_construction_plane(&["Through", "1", "2", "8"])
            .unwrap();
        assert!(viewport.set_construction_plane(&["Redo"]).is_err());
        assert_eq!(viewport.construction_plane().origin, Vec3::Z * 8.0);
        assert_eq!(viewport.camera, camera);

        viewport.plan_command(&[]).unwrap();
        assert!(viewport.set_construction_plane(&["Undo"]).is_err());
        viewport
            .set_construction_plane(&["Elevation", "1"])
            .unwrap();
        viewport.set_construction_plane(&["Undo"]).unwrap();
        assert_eq!(viewport.construction_plane().origin, Vec3::Z * 8.0);
        viewport.view_command("SetView", &["World", "Top"]).unwrap();
        viewport.set_construction_plane(&["Undo"]).unwrap();
        assert_eq!(viewport.construction_plane().origin, Vec3::Z * 2.0);
        viewport.set_construction_plane(&["Undo"]).unwrap();
        assert_eq!(viewport.explicit_construction_plane(), None);
        assert!(viewport.set_construction_plane(&["Undo"]).is_err());
    }

    #[test]
    fn construction_plane_changes_across_views_keep_independent_history() {
        let mut viewport = ViewportPanel::new();
        viewport
            .view_command("SetView", &["World", "Front"])
            .unwrap();
        let front_camera = viewport.camera;
        let front = viewport.construction_plane();
        viewport
            .set_construction_plane(&["All", "2", "3", "4"])
            .unwrap();
        assert_eq!(
            viewport.construction_plane(),
            Plane {
                origin: Vec3::new(2.0, 3.0, 4.0),
                ..front
            }
        );
        viewport
            .set_construction_plane(&["Through", "All", "7", "8", "9"])
            .unwrap();
        let front = viewport.construction_plane();
        assert_eq!(front.origin, Vec3::new(2.0, 8.0, 4.0));
        let top = viewport.construction_planes[&CameraView::Top];
        assert_eq!(top.origin, Vec3::new(2.0, 3.0, 9.0));
        assert_eq!(viewport.camera, front_camera);

        viewport.copy_cplane_command(&[]).unwrap();
        assert!(CameraView::ALL
            .iter()
            .all(|view| viewport.construction_planes[view] == front));
        viewport.view_command("SetView", &["World", "Top"]).unwrap();
        viewport.set_construction_plane(&["Undo"]).unwrap();
        assert_eq!(viewport.construction_plane(), top);
        assert_eq!(viewport.construction_planes[&CameraView::Front], front);

        viewport.plan_command(&[]).unwrap();
        let plan = viewport.camera.plan.unwrap();
        viewport
            .set_construction_plane(&["All", "0", "0", "0"])
            .unwrap();
        assert_eq!(
            viewport.camera.plan.unwrap().projection_plane,
            plan.projection_plane
        );
        assert_eq!(viewport.construction_plane().origin, Vec3::ZERO);
        viewport.set_construction_plane(&["Undo"]).unwrap();
        assert_eq!(viewport.construction_plane(), top);

        viewport.view_command("SetView", &["World", "Top"]).unwrap();
        viewport.apply_construction_plane(Some(Plane {
            origin: Vec3::new(-1e9, 0.0, 1e9),
            x_axis: (Vec3::X - Vec3::Z).normalized(),
            y_axis: Vec3::Y,
        }));
        let before = viewport.construction_planes.clone();
        assert!(viewport
            .set_construction_plane(&["Through", "All", "1e9", "0", "1e9"])
            .is_err());
        assert_eq!(viewport.construction_planes, before);
    }

    #[test]
    fn construction_planes_restore_between_views_and_reject_collinear_points() {
        let mut viewport = ViewportPanel::new();
        viewport.camera.view = CameraView::Top;
        viewport
            .set_construction_plane(&["3Point", "0", "0", "2", "1", "0", "2", "0", "1", "3"])
            .unwrap();
        let plane = viewport.construction_plane();
        assert_eq!(plane.origin, Vec3::new(0.0, 0.0, 2.0));
        assert_eq!(plane.x_axis, Vec3::X);
        assert!(plane.y_axis.dot(Vec3::new(0.0, 1.0, 1.0).normalized()) > 1.0 - 1e-12);
        let json = serde_json::to_string(&viewport.construction_planes).unwrap();
        viewport.construction_planes = serde_json::from_str(&json).unwrap();
        viewport.camera.view = CameraView::Front;
        assert_eq!(
            viewport.construction_plane(),
            default_plane(CameraView::Front)
        );
        viewport.camera.view = CameraView::Top;
        assert_eq!(viewport.construction_plane(), plane);
        assert!(viewport
            .set_construction_plane(&["3point", "0", "0", "0", "1", "0", "0", "2", "0", "0"])
            .is_err());
        assert_eq!(viewport.construction_plane(), plane);
        viewport
            .set_construction_plane(&["origin", "2", "4", "6"])
            .unwrap();
        assert_eq!(
            viewport.construction_plane(),
            Plane {
                origin: Vec3::new(2.0, 4.0, 6.0),
                ..plane
            }
        );
        viewport.set_construction_plane(&["reset"]).unwrap();
        assert_eq!(
            viewport.construction_plane(),
            default_plane(CameraView::Top)
        );
    }

    #[test]
    fn named_plane_restores_in_another_view_without_moving_its_camera() {
        let mut viewport = ViewportPanel::new();
        viewport.camera.view = CameraView::Top;
        viewport
            .set_construction_plane(&["3Point", "2", "3", "4", "2", "4", "4", "2", "3", "5"])
            .unwrap();
        let saved = viewport.construction_plane();
        viewport
            .named_cplane_command(&["save", "Fixture", "side"])
            .unwrap();
        assert!(viewport
            .named_cplane_command(&["save", "fixture", "side"])
            .is_err());
        let serialized = serde_json::to_string(&viewport.named_construction_planes).unwrap();
        viewport.named_construction_planes = serde_json::from_str(&serialized).unwrap();
        viewport.named_construction_planes.validate().unwrap();

        viewport.camera.view = CameraView::Right;
        viewport.camera.target = Vec3::new(9.0, 2.0, 1.0);
        let camera = crate::workspace::CameraMetadataV1::from(viewport.camera);
        viewport
            .named_cplane_command(&["restore", "FIXTURE", "SIDE"])
            .unwrap();
        assert_eq!(viewport.construction_plane(), saved);
        assert_eq!(
            crate::workspace::CameraMetadataV1::from(viewport.camera),
            camera
        );
        assert_eq!(viewport.construction_planes[&CameraView::Top], saved);
        assert_eq!(
            viewport
                .named_construction_planes
                .menu_entries(saved)
                .next(),
            Some(("Fixture side", true))
        );
    }

    #[test]
    fn updating_and_deleting_a_named_plane_preserves_the_active_plane() {
        let mut viewport = ViewportPanel::new();
        assert!(viewport.named_cplane_command(&["update", "Bench"]).is_err());
        viewport.named_cplane_command(&["save", "Bench"]).unwrap();
        viewport
            .set_construction_plane(&["Origin", "1", "2", "3"])
            .unwrap();
        let active = viewport.construction_plane();
        viewport.named_cplane_command(&["update", "bench"]).unwrap();
        viewport.set_construction_plane(&["Reset"]).unwrap();
        viewport
            .named_cplane_command(&["restore", "bench"])
            .unwrap();
        assert_eq!(viewport.construction_plane(), active);
        assert!(viewport
            .named_cplane_command(&["list"])
            .unwrap()
            .contains("Bench"));
        viewport.named_cplane_command(&["delete", "bench"]).unwrap();
        assert!(viewport.named_construction_planes.is_empty());
        assert_eq!(viewport.construction_plane(), active);
    }
}
