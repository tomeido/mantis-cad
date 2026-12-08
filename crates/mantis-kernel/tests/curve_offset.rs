use mantis_kernel::curve_offset::{offset_curve, OffsetCorner};
use mantis_kernel::polycurve::PolyCurve;
use mantis_kernel::{Curve, NurbsCurve, Plane, Vec3};

const TOLERANCE: f64 = 1e-5;

fn p(x: f64, y: f64) -> Vec3 {
    Vec3::new(x, y, 0.0)
}

fn line(a: Vec3, b: Vec3) -> Curve {
    Curve::Line { a, b }
}

fn rectangle() -> Curve {
    Curve::Polyline {
        points: vec![p(0.0, 0.0), p(4.0, 0.0), p(4.0, 3.0), p(0.0, 3.0)],
        closed: true,
    }
}

#[test]
fn signed_line_offset_respects_the_specified_plane_normal() {
    let source = line(Vec3::ZERO, Vec3::X);
    let result = offset_curve(&source, 2.0, Some(Vec3::Y), OffsetCorner::Sharp, TOLERANCE).unwrap();
    assert_eq!(result, [line(Vec3::Z * -2.0, Vec3::X - Vec3::Z * 2.0)]);
}

#[test]
fn circle_and_arc_keep_their_analytic_plane_and_direction() {
    let plane = Plane::from_normal(Vec3::Y, Vec3::X);
    let c = Curve::Circle { plane, radius: 3.0 };
    let offset = offset_curve(&c, 1.0, None, OffsetCorner::Sharp, TOLERANCE).unwrap();
    assert_eq!(offset, [Curve::Circle { plane, radius: 2.0 }]);
    let arc = Curve::Arc {
        plane,
        radius: 3.0,
        start_angle: 1.0,
        end_angle: 0.0,
    };
    let offset = offset_curve(&arc, 1.0, None, OffsetCorner::Sharp, TOLERANCE).unwrap();
    assert_eq!(
        offset,
        [Curve::Arc {
            plane,
            radius: 4.0,
            start_angle: 1.0,
            end_angle: 0.0
        }]
    );
    assert!(offset_curve(&c, 3.0, None, OffsetCorner::Sharp, TOLERANCE).is_err());
}

#[test]
fn inward_rectangle_offsets_are_trimmed_to_the_corner_intersections() {
    let result = offset_curve(&rectangle(), 0.5, None, OffsetCorner::Round, TOLERANCE).unwrap();
    assert_eq!(result.len(), 1);
    assert!(result[0].is_closed());
    let bounds = result[0].bbox();
    assert_eq!(bounds.min, p(0.5, 0.5));
    assert_eq!(bounds.max, p(3.5, 2.5));
    assert!((result[0].length() - 10.0).abs() < 1e-12);
}

#[test]
fn outside_corner_style_chamfers_rounds_or_leaves_a_gap() {
    let source = rectangle();
    let round = offset_curve(&source, -1.0, None, OffsetCorner::Round, TOLERANCE).unwrap();
    assert_eq!(round.len(), 1);
    assert!(round[0].is_closed());
    assert_eq!(
        round[0]
            .exploded()
            .iter()
            .filter(|c| matches!(c, Curve::Arc { .. }))
            .count(),
        4
    );
    assert!((round[0].length() - 14.0 - std::f64::consts::TAU).abs() < 1e-12);
    let chamfer = offset_curve(&source, -1.0, None, OffsetCorner::Chamfer, TOLERANCE).unwrap();
    assert!((chamfer[0].length() - 14.0 - 4.0 * 2f64.sqrt()).abs() < 1e-12);
    let sharp = offset_curve(&source, -1.0, None, OffsetCorner::Sharp, TOLERANCE).unwrap();
    assert!((sharp[0].length() - 22.0).abs() < 1e-12);
    let open = offset_curve(&source, -1.0, None, OffsetCorner::Open, TOLERANCE).unwrap();
    assert_eq!(open.len(), 4);
    assert!(open.iter().all(|part| !part.is_closed()));
}

#[test]
fn tangent_line_to_arc_stays_a_composite_of_analytic_parts() {
    let arc = Curve::Arc {
        plane: Plane::world_xy_at(Vec3::Y),
        radius: 1.0,
        start_angle: -std::f64::consts::FRAC_PI_2,
        end_angle: 0.0,
    };
    let source =
        Curve::PolyCurve(PolyCurve::new(vec![line(-Vec3::X, Vec3::ZERO), arc], false).unwrap());
    let output = offset_curve(&source, 0.2, None, OffsetCorner::Round, TOLERANCE).unwrap();
    assert_eq!(output.len(), 1);
    let parts = output[0].exploded();
    assert!(matches!(
        parts.as_slice(),
        [Curve::Line { .. }, Curve::Arc { .. }]
    ));
    assert!(parts[0].point_at(1.0).distance(parts[1].point_at(0.0)) < 1e-12);
    assert!((parts[1].length() - 0.8 * std::f64::consts::FRAC_PI_2).abs() < 1e-12);
}

#[test]
fn nurbs_offset_is_sampled_in_its_plane_and_nonplanar_input_errors() {
    let source = Curve::Nurbs(
        NurbsCurve::from_points(&[p(0.0, 0.0), p(1.0, 2.0), p(2.0, 0.0)], 2, false).unwrap(),
    );
    let result = offset_curve(&source, 0.2, Some(Vec3::Z), OffsetCorner::Round, TOLERANCE).unwrap();
    let [Curve::Polyline {
        points,
        closed: false,
    }] = result.as_slice()
    else {
        panic!()
    };
    assert!(points
        .iter()
        .any(|point| point.distance(p(1.0, 1.2)) < TOLERANCE));
    assert!(points.iter().all(|p| p.z == 0.0));
    let nonplanar = Curve::Polyline {
        points: vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z],
        closed: true,
    };
    assert!(offset_curve(&nonplanar, 0.2, None, OffsetCorner::Smooth, TOLERANCE).is_err());
}
