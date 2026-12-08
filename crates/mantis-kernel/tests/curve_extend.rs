use mantis_kernel::curve_extend::{extend_curve, ExtendEnd};
use mantis_kernel::polycurve::PolyCurve;
use mantis_kernel::{Curve, NurbsCurve, Plane, Vec3};
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, TAU};

#[test]
fn extend_both_line_ends_by_the_requested_distance() {
    let line = Curve::Line {
        a: Vec3::ZERO,
        b: Vec3::new(5., 0., 0.),
    };
    let extended = extend_curve(&line, 2., ExtendEnd::Both).unwrap();
    assert_eq!(extended.point_at(0.), Vec3::new(-2., 0., 0.));
    assert_eq!(extended.point_at(1.), Vec3::new(7., 0., 0.));
}

#[test]
fn a_clockwise_arc_keeps_its_radius_and_direction() {
    let arc = Curve::Arc {
        plane: Plane::world_xy(),
        radius: 2.,
        start_angle: 0.,
        end_angle: -FRAC_PI_2,
    };
    let extended = extend_curve(&arc, FRAC_PI_2, ExtendEnd::Start).unwrap();
    assert!(matches!(
        extended,
        Curve::Arc { radius: 2., start_angle, end_angle, .. }
            if start_angle == FRAC_PI_4 && end_angle == -FRAC_PI_2
    ));
    assert!((extended.length() - arc.length() - FRAC_PI_2).abs() < 1e-12);
    assert!(extended.point_at(1.).distance(arc.point_at(1.)) < 1e-12);
    assert!(extend_curve(&arc, TAU * 2., ExtendEnd::Both).is_err());
}

#[test]
fn extending_a_composite_changes_only_its_requested_terminal_piece() {
    let line = Curve::Line {
        a: Vec3::new(2., -3., 0.),
        b: Vec3::new(2., 0., 0.),
    };
    let arc = Curve::Arc {
        plane: Plane::world_xy(),
        radius: 2.,
        start_angle: 0.,
        end_angle: FRAC_PI_2,
    };
    let curve = Curve::PolyCurve(PolyCurve::new(vec![line.clone(), arc], false).unwrap());
    let extended = extend_curve(&curve, FRAC_PI_2, ExtendEnd::End).unwrap();
    let pieces = extended.exploded();
    assert_eq!(pieces[0], line);
    assert!(matches!(pieces[1], Curve::Arc { end_angle, .. } if end_angle == 3. * FRAC_PI_4));
}

#[test]
fn nurbs_extension_adds_a_line_tangent_without_changing_the_original_curve() {
    let curve = Curve::Nurbs(
        NurbsCurve::from_points(&[Vec3::ZERO, Vec3::X, Vec3::new(2., 2., 0.)], 2, false).unwrap(),
    );
    let extended = extend_curve(&curve, 0.5, ExtendEnd::Start).unwrap();
    let pieces = extended.exploded();
    assert_eq!(pieces[1], curve);
    assert_eq!(pieces[0].point_at(0.), Vec3::new(-0.5, 0., 0.));
    assert_eq!(pieces[0].point_at(1.), Vec3::ZERO);
}

#[test]
fn closed_and_degenerate_inputs_fail_cleanly() {
    let circle = Curve::Circle {
        plane: Plane::world_xy(),
        radius: 1.,
    };
    let point = Curve::Line {
        a: Vec3::ZERO,
        b: Vec3::ZERO,
    };
    assert!(extend_curve(&circle, 1., ExtendEnd::End).is_err());
    assert!(extend_curve(&point, 1., ExtendEnd::End).is_err());
    let line = Curve::Line {
        a: Vec3::ZERO,
        b: Vec3::X,
    };
    assert!(extend_curve(&line, 0., ExtendEnd::End).is_err());
}
