use mantis_kernel::curve_corner::{fillet_corners, line_corner, LineCorner};
use mantis_kernel::{Curve, Vec3};

fn line(a: [f64; 3], b: [f64; 3]) -> Curve {
    Curve::Line {
        a: Vec3::new(a[0], a[1], a[2]),
        b: Vec3::new(b[0], b[1], b[2]),
    }
}

#[test]
fn fillet_creates_an_exact_tangent_arc_and_preserves_remote_ends() {
    let a = line([5., 0., 0.], [0., 0., 0.]);
    let b = line([0., 5., 0.], [0., 0., 0.]);
    let corner = line_corner(&a, &b, LineCorner::Fillet { radius: 1. }, 1e-6).unwrap();
    let segments = corner.exploded();
    let [first, arc @ Curve::Arc { plane, radius, .. }, last] = segments.as_slice() else {
        panic!("expected a line, arc, and line");
    };
    assert_eq!(*radius, 1.0);
    assert!(plane.origin.distance(Vec3::new(1., 1., 0.)) < 1e-12);
    assert!(arc.point_at(0.0).distance(Vec3::X) < 1e-12);
    assert!(arc.point_at(1.0).distance(Vec3::Y) < 1e-12);
    assert!((arc.tangent_at(0.0) + Vec3::X).length() < 1e-12);
    assert!((arc.tangent_at(1.0) - Vec3::Y).length() < 1e-12);
    assert_eq!(first.point_at(0.0), Vec3::new(5., 0., 0.));
    assert_eq!(last.point_at(1.0), Vec3::new(0., 5., 0.));
    assert_eq!(first.point_at(1.0), arc.point_at(0.0));
    assert_eq!(last.point_at(0.0), arc.point_at(1.0));
}

#[test]
fn asymmetric_chamfer_extends_lines_to_their_bevel_in_3d() {
    let a = line([0., 0., 3.], [0., 0., 7.]);
    let b = line([0., 3., 0.], [0., 9., 0.]);
    let corner = line_corner(
        &a,
        &b,
        LineCorner::Chamfer {
            distances: [1., 2.],
        },
        1e-6,
    )
    .unwrap();
    let segments = corner.exploded();
    let [first, Curve::Line { a, b }, last] = segments.as_slice() else {
        panic!("expected three lines");
    };
    assert_eq!(*a, Vec3::Z);
    assert_eq!(*b, Vec3::Y * 2.);
    assert_eq!(first.point_at(0.0), Vec3::Z * 7.);
    assert_eq!(last.point_at(1.0), Vec3::Y * 9.);
}

#[test]
fn zero_radius_joins_at_the_sharp_intersection() {
    let a = line([3., 0., 0.], [1., 0., 0.]);
    let b = line([0., 1., 0.], [0., 3., 0.]);
    let corner = line_corner(&a, &b, LineCorner::Fillet { radius: 0. }, 1e-6).unwrap();
    let segments = corner.exploded();
    assert_eq!(segments.len(), 2);
    assert_eq!(segments[0].point_at(1.0), Vec3::ZERO);
    assert_eq!(segments[1].point_at(0.0), Vec3::ZERO);
}

#[test]
fn parallel_skew_and_overlapping_trims_fail_cleanly() {
    let a = line([0., 0., 0.], [3., 0., 0.]);
    let b = line([0., 0., 0.], [0., 2., 0.]);
    let parallel = line([0., 1., 0.], [3., 1., 0.]);
    let skew = line([0., 0., 1.], [0., 2., 1.]);
    let small = LineCorner::Fillet { radius: 1. };
    assert!(line_corner(&a, &parallel, small, 1e-6).is_err());
    assert!(line_corner(&a, &skew, small, 1e-6).is_err());
    assert!(line_corner(&a, &b, LineCorner::Fillet { radius: 3. }, 1e-6).is_err());
    assert!(line_corner(
        &a,
        &b,
        LineCorner::Chamfer {
            distances: [-1., 1.]
        },
        1e-6
    )
    .is_err());
}

#[test]
fn fillet_corners_closes_the_rounded_rectangle_at_its_seam() {
    let curve = Curve::Polyline {
        points: vec![
            Vec3::ZERO,
            Vec3::new(4., 0., 0.),
            Vec3::new(4., 3., 0.),
            Vec3::new(0., 3., 0.),
            Vec3::ZERO,
        ],
        closed: true,
    };
    let result = fillet_corners(&curve, 0.5).unwrap();
    assert!(result.is_closed());
    assert!(result.point_at(1.).distance(result.point_at(0.)) < 1e-12);
    let segments = result.exploded();
    assert_eq!(segments.len(), 8);
    assert!(segments
        .iter()
        .skip(1)
        .step_by(2)
        .all(|arc| { matches!(arc, Curve::Arc { radius, .. } if *radius == 0.5) }));
    assert!(fillet_corners(&curve, 2.).is_err());
}

#[test]
fn fillet_corners_uses_each_bends_plane_and_preserves_open_ends() {
    let points = vec![
        Vec3::ZERO,
        Vec3::new(3., 0., 0.),
        Vec3::new(3., 3., 0.),
        Vec3::new(3., 3., 3.),
    ];
    let curve = Curve::Polyline {
        points,
        closed: false,
    };
    let rounded = fillet_corners(&curve, 0.5).unwrap();
    let segments = rounded.exploded();
    let [_, Curve::Arc { plane: first, .. }, _, Curve::Arc { plane: last, .. }, _] =
        segments.as_slice()
    else {
        panic!("expected a separate arc at each bend");
    };
    assert!(first.x_axis.cross(first.y_axis).dot(Vec3::Z).abs() > 1. - 1e-12);
    assert!(last.x_axis.cross(last.y_axis).dot(Vec3::X).abs() > 1. - 1e-12);
    assert!(rounded.point_at(0.).distance(curve.point_at(0.)) < 1e-12);
    assert!(rounded.point_at(1.).distance(curve.point_at(1.)) < 1e-12);
}

#[test]
fn fillet_corners_accepts_a_compound_seam_within_polycurve_roundoff() {
    let base = 10_000_000.0;
    let segments = vec![
        line([base, base, 0.], [base + 4., base, 0.]),
        line([base + 4., base, 0.], [base + 4., base + 3., 0.]),
        line([base + 4., base + 3., 0.], [base, base + 3., 0.]),
        line([base, base + 3., 0.], [base, base + 1e-8, 0.]),
    ];
    let original =
        Curve::PolyCurve(mantis_kernel::polycurve::PolyCurve::new(segments, true).unwrap());
    let result = fillet_corners(&original, 0.5).unwrap();
    assert!(result.is_closed());
    assert_eq!(result.exploded().len(), 8);
}
