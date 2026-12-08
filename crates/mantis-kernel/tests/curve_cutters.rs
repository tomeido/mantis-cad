use mantis_kernel::curve::{curve_intersections, cut_curve, CurveIntersection};
use mantis_kernel::{Curve, NurbsCurve, Plane, Vec3};

const TOLERANCE: f64 = 1e-6;

fn p(x: f64, y: f64) -> Vec3 {
    Vec3::new(x, y, 0.0)
}

fn line(a: Vec3, b: Vec3) -> Curve {
    Curve::Line { a, b }
}

fn circle() -> Curve {
    Curve::Circle {
        plane: Plane::world_xy(),
        radius: 1.0,
    }
}

#[test]
fn crossing_lines_return_parameters_but_skew_lines_do_not_intersect() {
    let a = line(p(-1.0, 0.0), p(1.0, 0.0));
    let b = line(p(0.0, -1.0), p(0.0, 1.0));
    assert_eq!(
        curve_intersections(&a, &b, TOLERANCE).unwrap(),
        vec![CurveIntersection::Point {
            position: Vec3::ZERO,
            a: 0.5,
            b: 0.5,
        }]
    );
    let skew = line(Vec3::new(0.0, -1.0, 0.01), p(0.0, 1.0) + Vec3::Z * 0.01);
    assert!(curve_intersections(&a, &skew, TOLERANCE)
        .unwrap()
        .is_empty());
}

#[test]
fn overlap_follows_the_orientation_of_each_curve() {
    let a = line(p(-2.0, 0.0), p(2.0, 0.0));
    let b = line(p(1.0, 0.0), p(-1.0, 0.0));
    assert_eq!(
        curve_intersections(&a, &b, TOLERANCE).unwrap(),
        vec![CurveIntersection::Overlap {
            a: [0.25, 0.75],
            b: [1.0, 0.0]
        }]
    );

    let arc = Curve::Arc {
        plane: Plane::world_xy(),
        radius: 1.0,
        start_angle: 3.0,
        end_angle: 2.0,
    };
    let hits = curve_intersections(&circle(), &arc, TOLERANCE).unwrap();
    assert_eq!(hits.len(), 1, "{hits:?}");
    let CurveIntersection::Overlap { a, b } = hits[0] else {
        panic!()
    };
    assert!((a[0] - 2.0 / std::f64::consts::TAU).abs() < 1e-12);
    assert!((a[1] - 3.0 / std::f64::consts::TAU).abs() < 1e-12);
    assert!((b[0] - 1.0).abs() < 1e-12 && b[1].abs() < 1e-12);
}

#[test]
fn tangent_and_transverse_intersections_with_circles_are_unique() {
    let a = circle();
    let tangent = line(p(-2.0, 1.0), p(2.0, 1.0));
    assert_eq!(
        curve_intersections(&a, &tangent, 1e-9).unwrap(),
        vec![CurveIntersection::Point {
            position: Vec3::Y,
            a: 0.25,
            b: 0.5
        }]
    );
    let through = line(Vec3::X - Vec3::Z, Vec3::X + Vec3::Z);
    assert_eq!(
        curve_intersections(&through, &a, TOLERANCE).unwrap(),
        vec![CurveIntersection::Point {
            position: Vec3::X,
            a: 0.5,
            b: 0.0
        }]
    );
    let b = Curve::Circle {
        plane: Plane {
            origin: Vec3::X,
            ..Plane::world_xy()
        },
        radius: 1.0,
    };
    let intersections = curve_intersections(&a, &b, TOLERANCE).unwrap();
    assert_eq!(intersections.len(), 2);
    for hit in intersections {
        let CurveIntersection::Point {
            a: ta,
            b: tb,
            position,
        } = hit
        else {
            panic!()
        };
        assert!((position.x - 0.5).abs() < 1e-12);
        assert!(a.point_at(ta).distance(b.point_at(tb)) < 1e-12);
    }
}

#[test]
fn rational_line_intersection_preserves_nonuniform_parameter() {
    let rational = Curve::Nurbs(NurbsCurve {
        degree: 1,
        control_points: vec![p(-1.0, 0.0), p(1.0, 0.0)],
        knots: vec![0.0, 0.0, 1.0, 1.0],
        weights: vec![3.0, 1.0],
    });
    let hit = curve_intersections(&rational, &line(p(0.0, -1.0), p(0.0, 1.0)), TOLERANCE).unwrap();
    assert_eq!(
        hit,
        vec![CurveIntersection::Point {
            position: Vec3::ZERO,
            a: 0.75,
            b: 0.5
        }]
    );
    assert!(rational.point_at(0.75).length() < 1e-12);
}

#[test]
fn multispan_nurbs_can_be_cut_without_replacing_its_shape_with_chords() {
    let source = Curve::Nurbs(
        NurbsCurve::from_points(
            &[
                p(-2.0, 0.0),
                p(-1.0, 1.0),
                p(0.0, 2.0),
                p(1.0, 1.0),
                p(2.0, -1.0),
            ],
            3,
            false,
        )
        .unwrap(),
    );
    let cutter = line(p(0.25, -3.0), p(0.25, 3.0));
    let hits = curve_intersections(&source, &cutter, TOLERANCE).unwrap();
    assert_eq!(hits.len(), 1, "{hits:?}");
    let CurveIntersection::Point { a, b, .. } = hits[0] else {
        panic!()
    };
    assert!(source.point_at(a).distance(cutter.point_at(b)) <= TOLERANCE);
    let trimmed = cut_curve(&source, &[&cutter], TOLERANCE, Some(0.0))
        .unwrap()
        .unwrap();
    assert!(matches!(trimmed.as_slice(), [Curve::Nurbs(_)]));
    for n in 0..=5 {
        let s = f64::from(n) / 5.0;
        assert!(
            trimmed[0]
                .point_at(s)
                .distance(source.point_at(a + s * (1.0 - a)))
                < 1e-11
        );
    }
}

#[test]
fn a_tangent_to_a_bezier_is_one_hit() {
    let tangent = line(p(-2.0, 0.0), p(2.0, 0.0));
    let arch = Curve::Nurbs(
        NurbsCurve::from_points(&[p(-1.0, 1.0), p(0.0, -1.0), p(1.0, 1.0)], 2, false).unwrap(),
    );
    let hits = curve_intersections(&arch, &tangent, TOLERANCE).unwrap();
    assert_eq!(hits.len(), 1, "{hits:?}");
    let CurveIntersection::Point { a, .. } = hits[0] else {
        panic!()
    };
    assert!((a - 0.5).abs() < TOLERANCE);
}

#[test]
fn closed_splits_do_not_add_a_cut_at_the_seam() {
    let target = circle();
    let cutter = line(p(-2.0, 0.25), p(2.0, 0.25));
    let parts = cut_curve(&target, &[&cutter], TOLERANCE, None)
        .unwrap()
        .unwrap();
    assert_eq!(parts.len(), 2);
    for part in &parts {
        assert!(!part.is_closed());
        assert!((part.point_at(0.0).y - 0.25).abs() < 1e-10);
        assert!((part.point_at(1.0).y - 0.25).abs() < 1e-10);
    }
    let remainder = cut_curve(&target, &[&cutter], TOLERANCE, Some(0.25))
        .unwrap()
        .unwrap();
    assert_eq!(remainder.len(), 1);
    assert!(remainder[0].point_at(0.5).distance(-Vec3::Y) < 1e-12);
    let tangent = line(p(-2.0, 1.0), p(2.0, 1.0));
    let opened = cut_curve(&target, &[&tangent], TOLERANCE, None)
        .unwrap()
        .unwrap();
    assert_eq!(opened.len(), 1);
    assert!(!opened[0].is_closed());
    assert!(opened[0].point_at(0.0).distance(Vec3::Y) < 1e-12);
    assert!(opened[0].point_at(1.0).distance(Vec3::Y) < 1e-12);
}
