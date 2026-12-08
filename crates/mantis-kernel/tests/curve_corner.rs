use mantis_kernel::curve_corner::{line_corner, LineCorner};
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
