use mantis_kernel::curve_projection::project_curve_to_plane;
use mantis_kernel::polycurve::PolyCurve;
use mantis_kernel::{Curve, Mat4, Plane, Vec3};
use std::f64::consts::FRAC_1_SQRT_2;

#[test]
fn projection_hits_an_offset_plane_along_its_normal() {
    let plane = Plane::from_normal(Vec3::new(2., 3., 4.), Vec3::new(1., 2., 3.));
    let point = plane.point_at(1.5, -3.);
    let normal = plane.normal();
    let projected = Mat4::project_to_plane(&plane).transform_point(point + normal * 25.);
    assert!(projected.distance(point) < 1e-12);
}

#[test]
fn a_tilted_circle_projects_to_an_exact_rational_ellipse() {
    let circle = Curve::Circle {
        plane: Plane {
            origin: Vec3::new(0., 0., 3.),
            x_axis: Vec3::X,
            y_axis: Vec3::new(0., FRAC_1_SQRT_2, FRAC_1_SQRT_2),
        },
        radius: 2.,
    };
    let ellipse = project_curve_to_plane(&circle, &Plane::world_xy()).unwrap();
    assert!(matches!(ellipse, Curve::Nurbs(_)));
    assert!(ellipse.point_at(0.).distance(Vec3::X * 2.) < 1e-12);
    assert!(
        ellipse
            .point_at(0.25)
            .distance(Vec3::Y * (2. * FRAC_1_SQRT_2))
            < 1e-12
    );
    for point in ellipse.tessellate(80) {
        assert!(point.z.abs() < 1e-12);
        assert!(
            ((point.x / 2.).powi(2) + (point.y / (2. * FRAC_1_SQRT_2)).powi(2) - 1.).abs() < 1e-12
        );
    }
}

#[test]
fn the_remaining_composite_segments_keep_their_exact_junctions() {
    let a = Vec3::new(0., 0., 1.);
    let b = Vec3::new(2., 0., 1.);
    let c = Vec3::new(2., 0., 3.);
    let d = Vec3::new(2., 2., 3.);
    let poly = Curve::PolyCurve(
        PolyCurve::new(
            vec![
                Curve::Line { a, b },
                Curve::Line { a: b, b: c },
                Curve::Line { a: c, b: d },
            ],
            false,
        )
        .unwrap(),
    );
    let output = project_curve_to_plane(&poly, &Plane::world_xy())
        .unwrap()
        .exploded();
    assert_eq!(output.len(), 2);
    assert_eq!(output[0].point_at(1.), output[1].point_at(0.));
    assert_eq!(output[1].point_at(1.), Vec3::new(2., 2., 0.));
    assert!(project_curve_to_plane(&Curve::Line { a: b, b: c }, &Plane::world_xy()).is_err());
}
