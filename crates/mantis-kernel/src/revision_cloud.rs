//! Circular-arc revision clouds linked to an open or closed planar curve.

use super::regions::{edges, on_plane, profile_plane};
use crate::polycurve::{PolyCurve, MAX_POLYCURVE_SEGMENTS};
use crate::{Curve, Plane, Vec3};

pub use crate::polycurve::MAX_POLYCURVE_SEGMENTS as MAX_REVISION_CLOUD_SEGMENTS;

fn cloud_normal(curve: &Curve, reference: Plane) -> Result<Vec3, String> {
    let controls = curve.control_vertices()?;
    let reference_axes = [reference.normal(), reference.x_axis, reference.y_axis];
    if let Some((plane, scale)) = profile_plane(&controls) {
        if !on_plane(&controls, &plane, scale) {
            return Err("RevCloud needs a planar source curve.".into());
        }
        let normal = plane.normal();
        if curve.is_closed() {
            curve.area_properties().map_err(|_| {
                "A closed revision cloud needs a simple planar boundary with nonzero enclosed area."
            })?;
            let boundary: Vec<[f64; 2]> = curve
                .divide(64)
                .iter()
                .map(|point| {
                    let delta = (*point - plane.origin) / scale;
                    [delta.dot(plane.x_axis), delta.dot(plane.y_axis)]
                })
                .collect();
            let winding: f64 = edges(&boundary)
                .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
                .sum();
            if !winding.is_finite() || winding.abs() <= 1e-12 {
                return Err("The source curve has no consistent winding.".into());
            }
            return Ok(normal * winding.signum());
        }

        let alignment = reference_axes
            .iter()
            .map(|axis| normal.dot(*axis))
            .find(|alignment| alignment.abs() > 1e-8)
            .ok_or("RevCloud needs a valid construction plane.")?;
        Ok(normal * alignment.signum())
    } else {
        let direction = (curve.point_at(1.0) - curve.point_at(0.0)).normalized();
        if direction == Vec3::ZERO || !direction.is_finite() {
            return Err("RevCloud needs a nondegenerate source curve.".into());
        }
        reference_axes
            .iter()
            .map(|axis| (*axis - direction * axis.dot(direction)).normalized())
            .find(|normal| *normal != Vec3::ZERO && normal.is_finite())
            .ok_or_else(|| "RevCloud needs a valid construction plane.".into())
    }
}

/// Divide a curve by arc length and construct a circular arc on each chord.
/// Closed curves keep their seam and bulge outward unless flipped.
pub fn revision_cloud(
    curve: &Curve,
    divisions: usize,
    degrees: f64,
    flipped: bool,
    reference: Plane,
) -> Result<Curve, String> {
    let minimum = if curve.is_closed() { 3 } else { 2 };
    if !(minimum..=MAX_POLYCURVE_SEGMENTS).contains(&divisions) {
        return Err(format!(
            "RevCloud needs {minimum} to {MAX_POLYCURVE_SEGMENTS} segments."
        ));
    }
    if !curve.has_valid_structure() {
        return Err("RevCloud needs a nondegenerate source curve.".into());
    }
    let normal = cloud_normal(curve, reference)?;
    cloud_from_points(
        &curve.divide(divisions),
        curve.is_closed(),
        degrees,
        flipped,
        normal,
    )
}

/// Construct one circular arc per input chord, retaining the clicked vertices.
pub fn revision_cloud_through_points(
    points: &[Vec3],
    closed: bool,
    degrees: f64,
    flipped: bool,
    reference: Plane,
) -> Result<Curve, String> {
    let minimum = if closed { 3 } else { 2 };
    if !(minimum..=MAX_POLYCURVE_SEGMENTS).contains(&points.len()) {
        return Err(format!(
            "RevCloud needs {minimum} to {MAX_POLYCURVE_SEGMENTS} points."
        ));
    }
    let profile = Curve::Polyline {
        points: points.to_vec(),
        closed,
    };
    if !profile.has_valid_structure() {
        return Err("RevCloud needs distinct finite points.".into());
    }
    let normal = cloud_normal(&profile, reference)?;
    cloud_from_points(points, closed, degrees, flipped, normal)
}

fn cloud_from_points(
    points: &[Vec3],
    closed: bool,
    degrees: f64,
    flipped: bool,
    normal: Vec3,
) -> Result<Curve, String> {
    if !(90.0..=180.0).contains(&degrees) {
        return Err("RevCloud angle must be from 90 to 180 degrees.".into());
    }
    let normal = if flipped { -normal } else { normal };
    let bulge_per_chord = 0.5 * (degrees.to_radians() * 0.25).tan();
    let chords = points
        .iter()
        .copied()
        .zip(points.iter().copied().cycle().skip(1))
        .take(points.len() - usize::from(!closed));
    let mut segments = chords
        .map(|(a, b)| {
            let chord = b - a;
            let length = chord.length();
            let side = chord.cross(normal).normalized();
            if !length.is_finite() || length <= 1e-12 || side == Vec3::ZERO || !side.is_finite() {
                return Err("RevCloud encountered a degenerate chord.".into());
            }
            Curve::arc_through([a, a + chord * 0.5 + side * (length * bulge_per_chord), b])
        })
        .collect::<Result<Vec<_>, String>>()?;
    if segments.len() == 1 {
        return segments
            .pop()
            .ok_or_else(|| "RevCloud did not create an arc.".into());
    }
    Ok(Curve::PolyCurve(PolyCurve::new(segments, closed)?))
}

/// Redistribute the cloud over the source using a target chord length.
pub fn revision_cloud_by_chord_length(
    curve: &Curve,
    target: f64,
    degrees: f64,
    flipped: bool,
    reference: Plane,
) -> Result<Curve, String> {
    if !target.is_finite() || target <= 0.0 {
        return Err("RevCloud needs a finite positive chord length.".into());
    }
    if !curve.has_valid_structure() {
        return Err("RevCloud needs a nondegenerate source curve.".into());
    }
    let length = curve.length();
    if !length.is_finite() || length <= 0.0 {
        return Err("RevCloud needs a finite positive source curve length.".into());
    }
    let minimum = if curve.is_closed() { 3.0 } else { 2.0 };
    let divisions = (length / target).ceil().max(minimum);
    if divisions > MAX_POLYCURVE_SEGMENTS as f64 {
        return Err(format!(
            "This chord length needs more than {MAX_POLYCURVE_SEGMENTS} segments. Increase the chord length."
        ));
    }
    revision_cloud(curve, divisions as usize, degrees, flipped, reference)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_cloud_uses_true_circular_arcs_and_can_reverse_its_bulge() {
        let plane = Plane::world_xy();
        let circle = Curve::Circle { plane, radius: 5.0 };
        for flip in [false, true] {
            let Curve::PolyCurve(cloud) = revision_cloud(&circle, 8, 120.0, flip, plane).unwrap()
            else {
                panic!("expected a revision polycurve");
            };
            assert!(cloud.is_closed());
            assert_eq!(cloud.segments().len(), 8);
            for arc in cloud.segments() {
                let Curve::Arc {
                    start_angle,
                    end_angle,
                    ..
                } = arc
                else {
                    panic!("expected a circular arc");
                };
                assert!((end_angle - start_angle - 120f64.to_radians()).abs() < 1e-10);
                assert_eq!(arc.point_at(0.5).length() < 5.0, flip);
            }
        }
        let reversed = circle.reversed().unwrap();
        let cloud = revision_cloud(&reversed, 8, 120.0, false, plane).unwrap();
        assert!(cloud.point_at(1.0 / 16.0).length() > 5.0);
    }

    #[test]
    fn revision_cloud_points_use_each_literal_chord_and_keep_the_closed_seam() {
        let plane = Plane::world_xy();
        let points = [Vec3::ZERO, Vec3::X * 4.0, Vec3::new(4.0, 3.0, 0.0)];
        let open = revision_cloud_through_points(&points[..2], false, 120.0, false, plane).unwrap();
        assert!(matches!(open, Curve::Arc { .. }));
        let Curve::PolyCurve(closed) =
            revision_cloud_through_points(&points, true, 120.0, false, plane).unwrap()
        else {
            panic!("expected a closed revision cloud");
        };
        assert!(closed.is_closed());
        assert_eq!(closed.segments().len(), 3);
        for (arc, &point) in closed.segments().iter().zip(&points) {
            assert!(arc.point_at(0.0).distance(point) < 1e-10);
        }
        assert!(closed.segments()[2].point_at(1.0).distance(points[0]) < 1e-10);
        assert!(
            revision_cloud_through_points(&[points[0], points[0]], false, 120.0, false, plane)
                .is_err()
        );
    }

    #[test]
    fn target_chord_length_sets_the_division_count() {
        let plane = Plane::world_xy();
        let source = Curve::Circle { plane, radius: 5.0 };
        let Curve::PolyCurve(cloud) =
            revision_cloud_by_chord_length(&source, 2.0, 120.0, false, plane).unwrap()
        else {
            panic!("expected a revision cloud");
        };
        assert!(cloud.is_closed());
        assert_eq!(cloud.segments().len(), 16);
        assert!(cloud.segments().iter().all(|arc| {
            let chord = arc.point_at(0.0).distance(arc.point_at(1.0));
            chord > 1.9 && chord <= 2.0
        }));
        assert!(revision_cloud_by_chord_length(&source, 0.0, 120.0, false, plane).is_err());
        assert!(revision_cloud_by_chord_length(&source, 0.0001, 120.0, false, plane).is_err());
    }

    #[test]
    fn open_cloud_retains_endpoints_and_rejects_nonplanar_sources() {
        let plane = Plane::world_xy();
        let line = Curve::Line {
            a: Vec3::ZERO,
            b: Vec3::X * 4.0,
        };
        let cloud = revision_cloud(&line, 2, 180.0, false, plane).unwrap();
        assert!(!cloud.is_closed());
        assert!(cloud.point_at(0.0).distance(Vec3::ZERO) < 1e-12);
        assert!(cloud.point_at(1.0).distance(Vec3::X * 4.0) < 1e-12);
        assert!(cloud.point_at(0.25).distance(Vec3::new(1.0, -1.0, 0.0)) < 1e-12);
        let source = Curve::Polyline {
            points: vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z],
            closed: false,
        };
        assert!(revision_cloud(&source, 3, 120.0, false, plane).is_err());
    }
}
