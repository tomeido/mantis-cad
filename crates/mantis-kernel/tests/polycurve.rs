use mantis_kernel::ops::{extrude, planar_surface};
use mantis_kernel::polycurve::join_curves;
use mantis_kernel::{Curve, Plane, Vec3};

fn line(a: Vec3, b: Vec3) -> Curve {
    Curve::Line { a, b }
}

#[test]
fn unordered_reversed_lines_and_arc_join_as_a_closed_profile() {
    let arc = Curve::Arc {
        plane: Plane::world_xy(),
        radius: 1.0,
        start_angle: 0.0,
        end_angle: std::f64::consts::FRAC_PI_2,
    };
    let result = join_curves(
        &[line(Vec3::Y, Vec3::ZERO), line(Vec3::X, Vec3::ZERO), arc],
        0.001,
    )
    .unwrap();
    assert_eq!(result.len(), 1);
    let curve = &result[0];
    assert!(curve.is_closed());
    assert!((curve.length() - (2.0 + std::f64::consts::FRAC_PI_2)).abs() < 1e-12);
    let pieces = curve.exploded();
    assert_eq!(pieces.len(), 3);
    assert!(pieces
        .iter()
        .any(|piece| matches!(piece, Curve::Arc { .. })));
    assert!(
        curve
            .reversed()
            .unwrap()
            .point_at(0.0)
            .distance(curve.point_at(0.0))
            < 1e-12
    );
    assert!(planar_surface(curve, 192).unwrap().area() > 0.78);
    assert!((extrude(curve, Vec3::Z, 192).volume() - std::f64::consts::FRAC_PI_4).abs() < 1e-4);
}

#[test]
fn join_preserves_other_groups_and_leaves_ambiguous_branches_alone() {
    let branch = [
        line(Vec3::ZERO, Vec3::X),
        line(Vec3::ZERO, Vec3::Y),
        line(Vec3::ZERO, Vec3::Z),
    ];
    assert_eq!(join_curves(&branch, 0.001).unwrap(), branch);
    let a = line(Vec3::ZERO, Vec3::X);
    let near = Vec3::new(1.0002, 0.0, 0.0);
    let b = line(near, Vec3::new(4.0, 0.0, 0.0));
    let separate = line(Vec3::Y, Vec3::Y + Vec3::Z);
    let circle = Curve::Circle {
        plane: Plane::world_xy(),
        radius: 1.0,
    };
    let curves = [a.clone(), separate.clone(), b.clone(), circle.clone()];
    assert_eq!(join_curves(&curves, 0.0001).unwrap(), curves);
    let joined = join_curves(&curves, 0.0003).unwrap();
    assert_eq!(joined.len(), 3);
    assert_eq!(joined[1..], [separate, circle]);
    assert_eq!(joined[0].exploded(), [a, line(Vec3::X, near), b]);
    let divided = joined[0].divide(4);
    for (index, point) in divided.iter().enumerate() {
        assert!(point.distance(Vec3::X * index as f64) < 1e-12);
    }
    assert!(join_curves(&curves, f64::NAN).is_err());
}
