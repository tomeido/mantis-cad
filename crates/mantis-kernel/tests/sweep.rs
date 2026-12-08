use mantis_kernel::{sweep::sweep_one, Curve, Plane, Vec3};
use std::f64::consts::FRAC_PI_2;

fn line(a: [f64; 3], b: [f64; 3]) -> Curve {
    Curve::Line {
        a: Vec3::new(a[0], a[1], a[2]),
        b: Vec3::new(b[0], b[1], b[2]),
    }
}

#[test]
fn straight_rail_passes_through_two_sections_and_blends_between_them() {
    let rail = line([0., 0., 0.], [0., 0., 10.]);
    let low = line([0., 0., 0.], [2., 0., 0.]);
    let high = line([4., 0., 10.], [0., 0., 10.]);
    let mesh = sweep_one(&rail, &[high, low], 8, 4, 1e-6).unwrap();
    assert_eq!(mesh.positions.len(), 9 * 5);
    assert_eq!(mesh.triangle_count(), 8 * 4 * 2);
    for (row, expected_width) in [(0, 2.), (4, 3.), (8, 4.)] {
        assert_eq!(mesh.positions[row * 5], rail.point_at(row as f64 / 8.));
        assert!((mesh.positions[row * 5 + 4].x - expected_width).abs() < 1e-12);
    }
}

#[test]
fn curved_rail_transports_the_section_from_its_actual_station() {
    let rail = Curve::Arc {
        plane: Plane::world_xy(),
        radius: 5.,
        start_angle: 0.,
        end_angle: FRAC_PI_2,
    };
    let section = line([0., 5., 0.], [0., 7., 1.]);
    let mesh = sweep_one(&rail, &[section], 12, 4, 1e-6).unwrap();
    assert!((mesh.positions[4] - Vec3::new(7., 0., 1.)).length() < 1e-10);
    assert!((mesh.positions[12 * 5 + 4] - Vec3::new(0., 7., 1.)).length() < 1e-10);
}

#[test]
fn polyline_rail_vertices_and_polyline_section_corners_are_retained() {
    let bend = Vec3::new(2., 0., 0.);
    let corner = Vec3::new(0., 0., 1.);
    let rail = Curve::Polyline {
        points: vec![Vec3::ZERO, bend, Vec3::new(2., 5., 0.)],
        closed: false,
    };
    let section = Curve::Polyline {
        points: vec![Vec3::ZERO, corner, Vec3::new(0., 2., 1.)],
        closed: false,
    };
    let mesh = sweep_one(&rail, &[section], 4, 4, 1e-6).unwrap();
    assert!(mesh.positions.iter().any(|p| p.distance(bend) < 1e-10));
    assert!(mesh.positions.iter().any(|p| p.distance(corner) < 1e-10));
}

#[test]
fn closed_rail_and_section_share_mesh_indices_at_both_seams() {
    let rail = Curve::Circle {
        plane: Plane::world_xy(),
        radius: 5.,
    };
    // The section circle lies inside the rail and touches it at only one point.
    let section = Curve::Circle {
        plane: Plane::from_normal(Vec3::new(4., 0., 0.), Vec3::Y),
        radius: 1.,
    };
    let mesh = sweep_one(&rail, &[section], 16, 8, 1e-6).unwrap();
    assert_eq!(mesh.vertex_count(), 16 * 8);
    assert_eq!(mesh.triangle_count(), 16 * 8 * 2);
    let mut incidence = std::collections::BTreeMap::new();
    for &[a, b, c] in &mesh.indices {
        for (u, v) in [(a, b), (b, c), (c, a)] {
            *incidence.entry((u.min(v), u.max(v))).or_insert(0) += 1;
        }
    }
    assert!(incidence.values().all(|&count| count == 2));
}

#[test]
fn bad_section_contacts_are_rejected() {
    let rail = line([0., 0., 0.], [0., 0., 5.]);
    let miss = line([5., 0., 0.], [6., 0., 0.]);
    let overlap = line([0., 0., 1.], [0., 0., 2.]);
    let a = line([0., 0., 2.], [1., 0., 2.]);
    let b = line([0., 0., 2.], [0., 1., 2.]);
    assert!(sweep_one(&rail, &[miss], 8, 4, 1e-6).is_err());
    assert!(sweep_one(&rail, &[overlap], 8, 4, 1e-6).is_err());
    assert!(sweep_one(&rail, &[a, b], 8, 4, 1e-6).is_err());
}
