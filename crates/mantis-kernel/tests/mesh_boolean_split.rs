use mantis_kernel::{solid::split_boolean, Mesh, Plane, Vec3};

#[test]
fn boolean_split_partitions_a_target_and_rejects_a_cutter_with_no_cut() {
    let target = Mesh::box_mesh(&Plane::world_xy(), 3., 3., 3.);
    let cutter = Mesh::box_mesh(&Plane::world_xy_at(Vec3::new(1., 1., 1.)), 1., 1., 1.);
    let (outside, inside) = split_boolean(&target, &cutter, 1e-7).unwrap();
    assert!((outside.volume() - 26.).abs() < 1e-8);
    assert!((inside.volume() - 1.).abs() < 1e-8);
    assert_eq!(outside.bbox(), target.bbox());
    assert_eq!(inside.bbox(), cutter.bbox());
    assert!(split_boolean(&cutter, &target, 1e-7).is_err());

    let touching = Mesh::box_mesh(&Plane::world_xy_at(Vec3::new(3., 0., 0.)), 1., 1., 1.);
    assert!(split_boolean(&target, &touching, 1e-7).is_err());
}
