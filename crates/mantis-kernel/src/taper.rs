use crate::{
    curve_deform::{deform_curve_polyline, in_section},
    mesh_deform::{deform_mesh, validate_mesh},
    Curve, Mat4, Mesh, NurbsCurve, Plane, Vec3,
};

const MESH_LIMIT: &str =
    "Taper exceeds the mesh size limit. Use a longer axis or smaller scale change.";

struct TaperAxis {
    start: Vec3,
    axis: Vec3,
    length: f64,
    ratio: f64,
}

impl TaperAxis {
    fn new(start: Vec3, end: Vec3, start_radius: f64, end_radius: f64) -> Result<Self, String> {
        let delta = end - start;
        let length = delta.length();
        let axis = delta.normalized();
        if !start.is_finite() || !end.is_finite() || !length.is_finite() || axis == Vec3::ZERO {
            return Err("Taper needs two distinct, finite axis points.".into());
        }
        if !start_radius.is_finite()
            || !end_radius.is_finite()
            || start_radius <= 0.0
            || end_radius <= 0.0
        {
            return Err("Taper needs finite, positive start and end distances.".into());
        }
        let ratio = end_radius / start_radius;
        if !ratio.is_finite() || ratio <= 0.0 {
            return Err("Taper needs a finite, positive ratio of end to start distance.".into());
        }
        Ok(Self {
            start,
            axis,
            length,
            ratio,
        })
    }

    fn scale_at(&self, point: Vec3) -> Result<f64, String> {
        let station = (point - self.start).dot(self.axis) / self.length;
        let scale = self.ratio.mul_add(station, 1.0 - station);
        if scale.is_finite() && scale > 0.0 {
            Ok(scale)
        } else {
            Err("Taper would collapse or reverse a cross section. Extend the axis or adjust the distances.".into())
        }
    }

    fn point(&self, point: Vec3, scale: f64) -> Vec3 {
        let relative = point - self.start;
        let along = self.axis * relative.dot(self.axis);
        self.start + along + (relative - along) * scale
    }

    fn line(&self, a: Vec3, b: Vec3) -> Result<Curve, String> {
        let first = self.scale_at(a)?;
        let last = self.scale_at(b)?;
        let start = self.point(a, first);
        let end = self.point(b, last);
        let delta = b - a;
        let along = self.axis * delta.dot(self.axis);
        let radial = delta - along;
        let scale_change = last - first;
        if !start.is_finite() || !end.is_finite() {
            return Err("Taper exceeds the supported coordinate range.".into());
        }
        if radial.length() * scale_change.abs() <= 1e-12 {
            return Ok(Curve::Line { a: start, b: end });
        }
        let offset = a - self.start;
        let radial_start = offset - self.axis * offset.dot(self.axis);
        // The product of linear radial position and linear scale is quadratic.
        let tangent = along + radial * first + radial_start * scale_change;
        let control = start + tangent * 0.5;
        if !control.is_finite() {
            return Err("Taper exceeds the supported coordinate range.".into());
        }
        Ok(Curve::Nurbs(NurbsCurve {
            degree: 2,
            control_points: vec![start, control, end],
            weights: vec![1.0; 3],
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        }))
    }
}

/// Taper curves. Cross sections retain their analytic types and an oblique
/// straight line becomes an exact quadratic spline.
pub fn taper_curve(
    curve: &Curve,
    start: Vec3,
    end: Vec3,
    start_radius: f64,
    end_radius: f64,
) -> Result<Curve, String> {
    let taper = TaperAxis::new(start, end, start_radius, end_radius)?;
    if taper.ratio == 1.0 {
        return Ok(curve.clone());
    }
    if let Curve::Line { a, b } = curve {
        return taper.line(*a, *b);
    }
    let first = curve.point_at(0.0);
    let scale = taper.scale_at(first)?;
    if in_section(
        curve,
        &|point| {
            taper
                .scale_at(point)
                .is_ok_and(|value| (value - scale).abs() <= 1e-12)
        },
        &|axis, radius| {
            ((taper.ratio - 1.0) * axis.dot(taper.axis) * radius / taper.length).abs() <= 1e-12
        },
    ) {
        let center = start + taper.axis * (first - start).dot(taper.axis);
        let plane = Plane::from_normal(center, taper.axis);
        let matrix = Mat4::scaling_in_plane(&plane, Vec3::new(scale, scale, 1.0));
        return Ok(curve.transformed(&matrix));
    }
    let diagonal = curve.bbox().diagonal();
    let tolerance = (diagonal * 1e-3).max(1e-9);
    let step = 4.0 * tolerance / diagonal.max(tolerance);
    deform_curve_polyline(
        curve,
        "Taper",
        step,
        |point| taper.scale_at(point),
        |point, scale| Ok(taper.point(point, scale)),
    )
}

/// Keep axial positions fixed while changing the scale of the cross section
/// linearly from 1 at `start` to `end_radius / start_radius` at `end`.
pub fn taper_mesh(
    mesh: &Mesh,
    start: Vec3,
    end: Vec3,
    start_radius: f64,
    end_radius: f64,
) -> Result<Mesh, String> {
    let taper = TaperAxis::new(start, end, start_radius, end_radius)?;
    if taper.ratio == 1.0 {
        validate_mesh(mesh, "Taper", MESH_LIMIT)?;
        return Ok(mesh.clone());
    }
    let tolerance = (mesh.bbox().diagonal() * 1e-3).max(1e-9);
    deform_mesh(
        mesh,
        "Taper",
        MESH_LIMIT,
        |point| taper.scale_at(point),
        |a, b, from, to| {
            let edge = b - a;
            let radial = edge - taper.axis * edge.dot(taper.axis);
            // The taper scale and radial position both vary linearly along an edge.
            (to - from).abs() * radial.length() * 0.25 > tolerance
        },
        |point, scale| Ok(taper.point(point, scale)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{solid::check_mesh_topology, Plane};

    #[test]
    fn taper_preserves_exact_lines_and_circles_where_the_mapping_is_affine() {
        let start = Vec3::ZERO;
        let end = Vec3::Z * 4.0;
        let line = Curve::Line {
            a: Vec3::X,
            b: Vec3::new(1.0, 0.0, 4.0),
        };
        let tapered = taper_curve(&line, start, end, 2.0, 1.0).unwrap();
        let Curve::Line { a, b } = tapered else {
            panic!("expected a straight tapered line");
        };
        assert_eq!((a, b), (Vec3::X, Vec3::new(0.5, 0.0, 4.0)));

        let circle = Curve::Circle {
            plane: Plane::world_xy_at(Vec3::new(2.0, 0.0, 2.0)),
            radius: 0.5,
        };
        let tapered = taper_curve(&circle, start, end, 2.0, 1.0).unwrap();
        let Curve::Circle { plane, radius } = tapered else {
            panic!("expected an exact tapered circle");
        };
        assert!(plane.origin.distance(Vec3::new(1.5, 0.0, 2.0)) < 1e-9);
        assert!((radius - 0.375).abs() < 1e-9);
    }

    #[test]
    fn oblique_tapered_line_is_an_exact_quadratic() {
        let source = Curve::Line {
            a: Vec3::X,
            b: Vec3::new(2.0, 0.0, 4.0),
        };
        let tapered = taper_curve(&source, Vec3::ZERO, Vec3::Z * 4.0, 2.0, 1.0).unwrap();
        let Curve::Nurbs(spline) = &tapered else {
            panic!("expected an analytic quadratic curve");
        };
        assert_eq!(spline.degree, 2);
        assert_eq!(spline.control_points[1], Vec3::new(1.25, 0.0, 2.0));
        for t in [0.0, 0.1, 0.5, 0.9, 1.0] {
            let expected = Vec3::new((1.0 + t) * (1.0 - 0.5 * t), 0.0, 4.0 * t);
            assert!(tapered.point_at(t).distance(expected) < 1e-9);
        }
    }

    #[test]
    fn taper_scales_cross_sections_and_keeps_a_closed_frustum() {
        let source = Mesh::box_mesh(&Plane::world_xy(), 2.0, 2.0, 4.0);
        let mesh = taper_mesh(&source, Vec3::ZERO, Vec3::Z * 4.0, 2.0, 1.0).unwrap();
        for point in [
            Vec3::new(2.0, 2.0, 0.0),
            Vec3::new(0.75, 0.0, 2.0),
            Vec3::new(1.0, 1.0, 4.0),
        ] {
            assert!(mesh
                .positions
                .iter()
                .any(|candidate| candidate.distance(point) < 1e-9));
        }
        assert!((mesh.volume() - 28.0 / 3.0).abs() < 1e-8);
        let topology = check_mesh_topology(&mesh, 1e-7).unwrap();
        assert_eq!(topology.boundary_edges, 0);
        assert!(!topology.has_integrity_issues(), "{topology:?}");
    }

    #[test]
    fn taper_rejects_an_inverted_section_and_preserves_equal_radius_input() {
        let mesh = Mesh::box_mesh(&Plane::world_xy(), 2.0, 2.0, 4.0);
        assert_eq!(
            taper_mesh(&mesh, Vec3::ZERO, Vec3::Z, 1.0, 1.0).unwrap(),
            mesh
        );
        assert!(taper_mesh(&mesh, Vec3::ZERO, Vec3::Z, 1.0, 0.5).is_err());
        assert!(taper_mesh(&mesh, Vec3::Z, Vec3::Z, 1.0, 2.0).is_err());
        assert!(taper_mesh(&mesh, Vec3::ZERO, Vec3::Z, 0.0, 2.0).is_err());
    }
}
