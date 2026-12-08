use mantis_kernel::{sweep::sweep_two, Curve, Vec3};

fn line(a: [f64; 3], b: [f64; 3]) -> Curve {
    Curve::Line {
        a: Vec3::new(a[0], a[1], a[2]),
        b: Vec3::new(b[0], b[1], b[2]),
    }
}

#[test]
fn surface_edges_follow_both_rails_with_an_opposite_direction() {
    let a = line([0., 0., 0.], [0., 10., 0.]);
    let b = line([4., 10., 0.], [2., 0., 0.]);
    let section = Curve::Polyline {
        points: vec![Vec3::new(2., 0., 0.), Vec3::new(1., 0., 1.), Vec3::ZERO],
        closed: false,
    };
    let mesh = sweep_two(&a, &b, &[section], 8, 4, 1e-6).unwrap();
    assert_eq!(mesh.triangle_count(), 8 * 4 * 2);
    for r in 0..=8 {
        let t = r as f64 / 8.0;
        assert!(mesh.positions[r * 5].distance(a.point_at(t)) < 1e-12);
        assert!(mesh.positions[r * 5 + 4].distance(b.point_at(1.0 - t)) < 1e-12);
    }
    assert_eq!(mesh.positions[2], Vec3::new(1., 0., 1.));
    assert_eq!(mesh.positions[8 * 5 + 2], Vec3::new(2., 10., 2.));
}

#[test]
fn samples_pass_through_paired_stations_with_different_rail_parameters() {
    let a = line([0., 0., 0.], [0., 8., 0.]);
    let b = line([4., 0., 0.], [4., 12., 0.]);
    let section = line([0., 3., 0.], [4., 7., 0.]);
    let mesh = sweep_two(&a, &b, std::slice::from_ref(&section), 4, 4, 1e-6).unwrap();
    assert!(mesh
        .positions
        .iter()
        .any(|point| point.distance(section.point_at(0.5)) < 1e-12));
    for row in mesh.positions.chunks_exact(5) {
        assert_eq!(row[0].x, 0.);
        assert_eq!(row[4].x, 4.);
    }
}

#[test]
fn mismatched_or_crossing_stations_return_an_error() {
    let a = line([0., 0., 0.], [0., 8., 0.]);
    let b = line([4., 0., 0.], [4., 8., 0.]);
    let sections = [
        line([0., 1., 0.], [4., 1., 0.]),
        line([0., 3., 0.], [4., 6., 0.]),
        line([0., 6., 0.], [4., 4., 0.]),
    ];
    assert!(sweep_two(&a, &b, &sections, 8, 4, 1e-6).is_err());
    let missed = line([0., 1., 0.], [3., 1., 0.]);
    assert!(sweep_two(&a, &b, &[missed], 8, 4, 1e-6).is_err());
}
