use super::CameraView;
use mantis_kernel::{Mat4, Plane, Vec3};
use std::collections::BTreeMap;

pub type ConstructionPlanes = BTreeMap<CameraView, Plane>;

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

fn coordinates(values: &[&str]) -> Result<Vec3, String> {
    let number = |value: &str| {
        value
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite() && n.abs() <= 1.0e9)
            .ok_or_else(|| format!("'{value}' is not a finite coordinate within ±1,000,000,000."))
    };
    Ok(Vec3::new(
        number(values[0])?,
        number(values[1])?,
        number(values[2])?,
    ))
}

pub(super) fn from_command(args: &[&str], current: Plane) -> Result<Option<Plane>, String> {
    let plane = match args.split_first() {
        Some((mode, [])) if mode.eq_ignore_ascii_case("reset") => return Ok(None),
        Some((mode, xyz)) if mode.eq_ignore_ascii_case("origin") && xyz.len() == 3 => Plane {
            origin: coordinates(xyz)?,
            ..current
        },
        Some((mode, xyz)) if mode.eq_ignore_ascii_case("3point") && xyz.len() == 9 => {
            let origin = coordinates(&xyz[..3])?;
            let x_axis = (coordinates(&xyz[3..6])? - origin).normalized();
            let guide = (coordinates(&xyz[6..])? - origin).normalized();
            let normal = x_axis.cross(guide).normalized();
            if normal == Vec3::ZERO {
                return Err("CPlane 3Point needs three distinct, noncollinear points.".into());
            }
            Plane {
                origin,
                x_axis,
                y_axis: normal.cross(x_axis).normalized(),
            }
        }
        _ => return Err("Use CPlane 3Point with three XYZ points, CPlane origin with one XYZ point, or CPlane reset.".into()),
    };
    Ok(Some(plane))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::ViewportPanel;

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
}
