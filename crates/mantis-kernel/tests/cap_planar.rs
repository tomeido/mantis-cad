use mantis_kernel::{ops, solid, Curve, Plane, Vec3};
use std::f64::consts::PI;

fn circle(radius: f64, height: f64) -> Curve {
    Curve::Circle {
        plane: Plane::world_xy_at(Vec3::new(0., 0., height)),
        radius,
    }
}

#[test]
fn cap_closes_both_cylinder_openings_without_duplicate_boundary_vertices() {
    let input = ops::loft(&[circle(2., 0.), circle(2., 3.)], 48).unwrap();
    let capped = solid::cap_planar_holes(&input, 1e-6).unwrap();
    assert_eq!(capped.vertex_count(), input.vertex_count());
    assert_eq!(
        capped.triangle_count() - input.triangle_count(),
        2 * (48 - 2)
    );
    assert!((capped.volume() - PI * 4. * 3.).abs() < 0.2);
    solid::validate_closed(&capped, 1e-6).unwrap();
}

#[test]
fn cap_orients_a_consistently_inward_open_shell_outward() {
    let mut input = ops::loft(&[circle(2., 0.), circle(2., 3.)], 16).unwrap();
    for triangle in &mut input.indices {
        triangle.swap(1, 2);
    }
    let capped = solid::cap_planar_holes(&input, 1e-6).unwrap();
    assert!(capped.volume() > 0.0);
    solid::validate_closed(&capped, 1e-6).unwrap();
}

#[test]
fn fill_closes_a_twisted_boundary_that_cap_rejects() {
    let mut input = ops::loft(&[circle(2., 0.), circle(2., 3.)], 16).unwrap();
    input.positions[16].z += 0.5;
    assert!(solid::cap_planar_holes(&input, 1e-6).is_err());
    let filled = solid::fill_mesh_holes(&input, 1e-6).unwrap();
    assert_eq!(filled.vertex_count(), input.vertex_count());
    assert_eq!(
        filled.triangle_count() - input.triangle_count(),
        2 * (16 - 2)
    );
    assert_eq!(filled.bbox(), input.bbox());
    solid::validate_closed(&filled, 1e-6).unwrap();

    let closed = ops::extrude(&circle(2., 0.), Vec3::Z * 3., 16);
    assert!(solid::cap_planar_holes(&closed, 1e-6).is_err());
    assert!(solid::fill_mesh_holes(&closed, 1e-6).is_err());
}

#[test]
fn fill_one_hole_selects_the_nearest_boundary_and_preserves_other_openings() {
    let input = ops::loft(&[circle(2., 0.), circle(2., 3.)], 16).unwrap();
    assert!(solid::fill_mesh_hole(&input, None, 1e-6).is_err());
    let partial = solid::fill_mesh_hole(&input, Some(Vec3::new(2., 0., 3.)), 1e-6).unwrap();
    assert_eq!(partial.triangle_count() - input.triangle_count(), 14);
    let boundaries = solid::mesh_border(&partial, 1e-6).unwrap();
    assert_eq!(boundaries.len(), 1);
    assert_eq!(boundaries[0].bbox().max.z, 0.);

    let closed = solid::fill_mesh_hole(&partial, None, 1e-6).unwrap();
    assert_eq!(closed.triangle_count() - partial.triangle_count(), 14);
    solid::validate_closed(&closed, 1e-6).unwrap();
}

#[test]
fn cap_rejects_overlapping_disks_at_nested_coplanar_openings() {
    let mut input = ops::loft(&[circle(3., 0.), circle(3., 3.)], 24).unwrap();
    let inner = ops::loft(&[circle(1., 0.), circle(1., 3.)], 24).unwrap();
    input.append(&inner);
    assert!(solid::cap_planar_holes(&input, 1e-6).is_err());
}
