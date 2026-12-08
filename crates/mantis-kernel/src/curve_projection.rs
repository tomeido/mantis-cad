//! Orthogonal curve projection onto a construction plane.

use crate::math::EPS;
use crate::polycurve::PolyCurve;
use crate::{BBox, Curve, Mat4, Plane, Vec3};

fn extent(curve: &Curve) -> f64 {
    match curve {
        Curve::Nurbs(nurbs) => BBox::from_points(&nurbs.control_points).diagonal(),
        other => other.bbox().diagonal(),
    }
}

/// Project a curve onto a plane while preserving its exact affine control
/// geometry. Drop collapsed segments of composite curves so their projected
/// connectivity survives replay and serialization.
pub fn project_curve_to_plane(curve: &Curve, plane: &Plane) -> Result<Curve, String> {
    if plane.normal() == Vec3::ZERO || !plane.origin.is_finite() {
        return Err("Provide a valid projection plane.".into());
    }
    let transform = Mat4::project_to_plane(plane);
    let projected = if let Curve::PolyCurve(poly) = curve {
        let mut pieces: Vec<_> = poly
            .segments()
            .iter()
            .map(|segment| segment.transformed(&transform))
            .filter(|segment| extent(segment) > EPS)
            .collect();
        match pieces.len() {
            0 => return Err("The curve collapses to a point on the projection plane.".into()),
            1 => pieces.pop().unwrap(),
            _ => Curve::PolyCurve(PolyCurve::new(pieces, poly.is_closed())?),
        }
    } else {
        curve.transformed(&transform)
    };
    let result_extent = extent(&projected);
    if !result_extent.is_finite() || result_extent <= EPS {
        return Err("The curve collapses to a point on the projection plane.".into());
    }
    Ok(projected)
}
